//! Fixed-size, allocation-free aggregation of sealed actor counter banks.
//! Map and session digests and the exact sorted incarnation roster are supplied
//! by a trusted lifecycle coordinator. This module does not authenticate them
//! or prove that the roster contains every admitted actor.
use crate::{QuiescentBank, Snapshot, Writer};

pub type Digest = [u8; 32];

/// Serialized, allocation-free incarnation issuance. One non-resetting
/// issuer must be owned by the coordinator for the entire session. Creating
/// a second issuer, or restarting one in the same session, is not safe
/// issuance; the type does not authenticate a session or its persistence.
/// Deliberately neither Copy nor Clone. Exhaustion is terminal.
pub struct IncarnationIssuer {
    last: u64,
}

impl IncarnationIssuer {
    pub const fn new() -> Self { Self { last: 0 } }
    /// Reserve a fresh nonzero ID; a failed spawn must not return it.
    pub fn issue(&mut self) -> Option<core::num::NonZeroU64> {
        let next = self.last.checked_add(1)?;
        self.last = next;
        core::num::NonZeroU64::new(next)
    }
}
impl Default for IncarnationIssuer {
    fn default() -> Self { Self::new() }
}


#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActorSnapshot<const N: usize> {
    pub incarnation: u64,
    pub map: Digest,
    pub session: Digest,
    pub status: Snapshot,
    pub hits: [u32; N],
}

/// Bank identity is immutable. The trusted coordinator must still guarantee
/// unique incarnations across instances and authentic receipt transport.
pub struct ActorCoverageBank<const N: usize> {
    incarnation: u64,
    map: Digest,
    session: Digest,
    bank: QuiescentBank<N>,
}
impl<const N: usize> ActorCoverageBank<N> {
    pub fn new(incarnation: u64, map: Digest, session: Digest) -> Option<Self> {
        if incarnation == 0 || N == 0 { return None; }
        Some(Self { incarnation, map, session, bank: QuiescentBank::new() })
    }
    pub fn admit(&self) -> Option<Writer<'_, N>> { self.bank.admit() }
    pub fn seal(&self) { self.bank.seal(); }
    /// No receipt until admission closes and all admitted writers retire.
    pub fn actor_snapshot(&self) -> Option<ActorSnapshot<N>> {
        let mut hits = [0; N];
        let status = self.bank.try_snapshot(&mut hits);
        if status == Snapshot::Pending { return None; }
        Some(ActorSnapshot { incarnation: self.incarnation, map: self.map,
            session: self.session, status, hits })
    }
}

/// A borrowed receipt permits dynamically sized cohorts without copying
/// counter arrays or reserving one giant stack allocation for all receipts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActorSnapshotRef<'a, const N: usize> {
    pub incarnation: u64,
    pub map: &'a Digest,
    pub session: &'a Digest,
    pub status: Snapshot,
    pub hits: &'a [u32; N],
}

impl<const N: usize> ActorSnapshot<N> {
    pub fn as_ref(&self) -> ActorSnapshotRef<'_, N> {
        ActorSnapshotRef { incarnation: self.incarnation, map: &self.map,
            session: &self.session, status: self.status, hits: &self.hits }
    }
}

impl<const N: usize> ActorCoverageBank<N> {
    /// Caller-owned storage avoids materializing a second counter array on
    /// the stack. Pending admission leaves the supplied output untouched.
    pub fn actor_snapshot_into<'a>(&'a self, hits: &'a mut [u32; N])
        -> Option<ActorSnapshotRef<'a, N>>
    {
        let status = self.bank.try_snapshot(hits);
        if status == Snapshot::Pending { return None; }
        Some(ActorSnapshotRef { incarnation: self.incarnation,
            map: &self.map, session: &self.session, status, hits })
    }
}

/// Validate a complete roster before modifying output. The scratch array may
/// change on rejection. Identical receipts are not idempotent within a batch:
/// duplicate incarnations are rejected rather than double counted.
/// MAX is a conservative loss sentinel, even when the exact sum reaches MAX.
/// No allocations, resets, guest callbacks, or per-hit I/O.
pub fn aggregate_actor_snapshots<const N: usize, const M: usize>(
    map: &Digest, session: &Digest,
    expected: &[u64; M], receipts: &[ActorSnapshot<N>; M],
    seen: &mut [bool; M], out: &mut [u32; N],
) -> Option<Snapshot> {
    aggregate_impl(map, session, expected, receipts.len(), seen, out, |i| receipts[i].as_ref())
}

/// Slice-based adapter for actor cohorts whose size is known only at run
/// time. Uses the exact same validation and aggregation core as the fixed
/// array entry point; caller owns all storage and scratch.
pub fn aggregate_actor_snapshot_refs<const N: usize>(
    map: &Digest, session: &Digest, expected: &[u64],
    receipts: &[ActorSnapshotRef<'_, N>], seen: &mut [bool], out: &mut [u32; N],
) -> Option<Snapshot> {
    aggregate_impl(map, session, expected, receipts.len(), seen, out, |i| receipts[i])
}

pub(crate) fn aggregate_impl<'a, const N: usize>(
    map: &Digest, session: &Digest, expected: &[u64], count: usize,
    seen: &mut [bool], out: &mut [u32; N],
    receipt_at: impl Fn(usize) -> ActorSnapshotRef<'a, N>,
) -> Option<Snapshot> {
    if N == 0 || expected.is_empty() || expected.len() != count ||
        seen.len() != count || expected.first() == Some(&0) ||
        expected.windows(2).any(|p| p[0] >= p[1]) {
        return None;
    }
    seen.fill(false);
    for n in 0..count {
        let receipt = receipt_at(n);
        let i = expected.binary_search(&receipt.incarnation).ok()?;
        if seen[i] || receipt.map != map || receipt.session != session ||
            receipt.status == Snapshot::Pending ||
            (receipt.status == Snapshot::Saturated) != receipt.hits.contains(&u32::MAX) {
            return None;
        }
        seen[i] = true;
    }
    out.fill(0);
    for n in 0..count {
        let receipt = receipt_at(n);
        for (dst, src) in out.iter_mut().zip(receipt.hits.iter()) {
            *dst = dst.saturating_add(*src);
        }
    }
    Some(if out.contains(&u32::MAX) { Snapshot::Saturated } else { Snapshot::Complete })
}

/// Immutable aggregate backed by caller-owned storage. Exactly one local
/// handoff per prepared value; diagnostic reads do not consume it. The
/// trusted coordinator must create at most one value for the frozen healthy
/// run and authenticate every receipt. This is not durable delivery or a
/// scheduler admission/cleanup proof. No allocation or guest callbacks.
pub struct PreparedCohort<'a, const N: usize> {
    hits: &'a [u32; N],
    status: Snapshot,
    published: bool,
}
impl<'a, const N: usize> PreparedCohort<'a, N> {
    pub fn prepare(
        map: &Digest, session: &Digest, expected: &[u64],
        receipts: &[ActorSnapshotRef<'_, N>], seen: &mut [bool],
        storage: &'a mut [u32; N],
    ) -> Option<Self> {
        let status = aggregate_actor_snapshot_refs(map, session, expected, receipts, seen, storage)?;
        Some(Self { hits: storage, status, published: false })
    }
    pub fn snapshot(&self) -> (Snapshot, &[u32; N]) {
        (self.status, self.hits)
    }
    pub fn publish(&mut self) -> Option<(Snapshot, &[u32; N])> {
        if self.published { return None; }
        self.published = true;
        Some(self.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAP: Digest = [1; 32];
    const SESSION: Digest = [2; 32];
    const MAX: u32 = u32::MAX;
    fn receipt(incarnation: u64, hits: [u32; 2]) -> ActorSnapshot<2> {
        ActorSnapshot { incarnation, map: MAP, session: SESSION,
            status: if hits.contains(&MAX) { Snapshot::Saturated } else { Snapshot::Complete }, hits }
    }

    #[test]
    fn session_issuer_never_wraps_or_reuses_an_id() {
        let mut issuer = IncarnationIssuer::new();
        for want in 1..=1024 {
            assert_eq!(issuer.issue().unwrap().get(), want);
        }
        // Private state injection exercises the actual boundary without
        // iterating through the entire u64 space.
        let mut exhausted = IncarnationIssuer { last: u64::MAX - 2 };
        assert_eq!(exhausted.issue().unwrap().get(), u64::MAX - 1);
        assert_eq!(exhausted.issue().unwrap().get(), u64::MAX);
        for _ in 0..3 {
            assert!(exhausted.issue().is_none());
            assert_eq!(exhausted.last, u64::MAX);
        }
    }

    #[test]
    fn prepared_cohort_publishes_once_but_diagnostics_repeat() {
        let rows = [receipt(1,[1,MAX-1]),receipt(2,[2,1])];
        let refs = rows.each_ref().map(ActorSnapshot::as_ref);
        let mut storage = [71,83];
        let mut seen = [false;2];
        assert!(PreparedCohort::prepare(&MAP,&SESSION,&[1,2],&refs[..1],&mut seen,&mut storage).is_none());
        assert_eq!(storage,[71,83]);
        let mut cohort = PreparedCohort::prepare(&MAP,&SESSION,&[1,2],&refs,&mut seen,&mut storage).unwrap();
        assert_eq!(cohort.snapshot(),(Snapshot::Saturated,&[3,MAX]));
        assert_eq!(cohort.snapshot(),(Snapshot::Saturated,&[3,MAX]));
        assert_eq!(cohort.publish(),Some((Snapshot::Saturated,&[3,MAX])));
        assert!(cohort.publish().is_none());
        assert_eq!(cohort.snapshot(),(Snapshot::Saturated,&[3,MAX]));
        let one = [receipt(1,[7,9])];
        let refs = one.each_ref().map(ActorSnapshot::as_ref);
        let mut storage = [0;2];
        let mut good = PreparedCohort::prepare(&MAP,&SESSION,&[1],&refs,&mut [false],&mut storage).unwrap();
        assert_eq!(good.publish(),Some((Snapshot::Complete,&[7,9])));
        assert!(good.publish().is_none());
        assert_eq!(good.snapshot(),(Snapshot::Complete,&[7,9]));
    }

    #[test]
    fn same_boundary_vectors_as_native_reference() {
        let values = [0, 1, MAX - 1, MAX];
        let orders = [[0,1,2],[0,2,1],[1,0,2],[1,2,0],[2,0,1],[2,1,0]];
        let expected = [1,2,3];
        let mut seen = [false; 3];
        let mut out = [0; 2];
        let mut cases = 0;
        for n in 0..4096 {
            let mut x = n;
            let mut rows = [receipt(1,[0;2]),receipt(2,[0;2]),receipt(3,[0;2])];
            let mut total = [0u64; 2];
            for row in &mut rows {
                let a = values[x % 4]; x /= 4;
                let b = values[x % 4]; x /= 4;
                *row = receipt(row.incarnation,[a,b]);
                total[0] += u64::from(a); total[1] += u64::from(b);
            }
            let oracle = total.map(|v| v.min(u64::from(MAX)) as u32);
            let status = if oracle.contains(&MAX) { Snapshot::Saturated } else { Snapshot::Complete };
            for order in orders {
                let perm = order.map(|i| rows[i]);
                assert_eq!(aggregate_actor_snapshots(&MAP,&SESSION,&expected,&perm,&mut seen,&mut out),Some(status));
                assert_eq!(out, oracle);
                let refs = perm.each_ref().map(ActorSnapshot::as_ref);
                let mut borrowed_out = [17; 2];
                assert_eq!(aggregate_actor_snapshot_refs(&MAP,&SESSION,&expected,&refs,&mut seen,&mut borrowed_out),Some(status));
                assert_eq!(borrowed_out, out);
                cases += 1;
            }
        }
        assert_eq!(cases,24576);
    }

    #[test]
    fn invalid_receipts_leave_output_unchanged() {
        let good = [receipt(1,[1,0]),receipt(2,[1,0]),receipt(3,[1,0])];
        let mut seen = [false;3];
        for mutation in 0..10 {
            let mut rows = good;
            let mut expected = [1,2,3];
            let mut out = [71,83];
            match mutation {
                0 => rows[2].incarnation = 2,
                1 => rows[2].incarnation = 4,
                2 => rows[2].map[0] = 9,
                3 => rows[2].session[0] = 9,
                4 => rows[2].status = Snapshot::Pending,
                5 => rows[2].hits[0] = MAX,
                6 => rows[2].status = Snapshot::Saturated,
                7 => expected[1] = 1,
                8 => expected[0] = 0,
                9 => expected.swap(0,1),
                _ => unreachable!(),
            }
            assert_eq!(aggregate_actor_snapshots(&MAP,&SESSION,&expected,&rows,&mut seen,&mut out),None);
            assert_eq!(out,[71,83]);
            let refs = rows.each_ref().map(ActorSnapshot::as_ref);
            assert_eq!(aggregate_actor_snapshot_refs(&MAP,&SESSION,&expected,&refs,&mut seen,&mut out),None);
            assert_eq!(out,[71,83]);
        }
        let good_refs = good.each_ref().map(ActorSnapshot::as_ref);
        let mut out = [71,83];
        assert_eq!(aggregate_actor_snapshot_refs(&MAP,&SESSION,&[1,2,3],&good_refs[..2],&mut seen,&mut out),None);
        assert_eq!(aggregate_actor_snapshot_refs(&MAP,&SESSION,&[1,2,3],&good_refs,&mut seen[..2],&mut out),None);
        assert_eq!(out,[71,83]);
        let mut out = [9;2];
        assert_eq!(aggregate_actor_snapshots::<2,0>(&MAP,&SESSION,&[],&[],&mut [],&mut out),None);
        assert_eq!(out,[9;2]);
        let empty = ActorSnapshot { incarnation: 1, map: MAP, session: SESSION, status: Snapshot::Complete, hits: [] };
        assert_eq!(aggregate_actor_snapshots::<0,1>(&MAP,&SESSION,&[1],&[empty],&mut [false],&mut []),None);
    }

    #[test]
    fn real_quiescent_banks_gate_receipts_before_aggregation() {
        let a = ActorCoverageBank::<2>::new(1, MAP, SESSION).unwrap();
        let b = ActorCoverageBank::<2>::new(2, MAP, SESSION).unwrap();
        let wa = a.admit().unwrap();
        let wb = b.admit().unwrap();
        wa.hit::<0>(); wb.hit::<0>(); wb.hit::<1>();
        assert!(a.actor_snapshot().is_none());
        let mut pending = [71;2];
        assert!(a.actor_snapshot_into(&mut pending).is_none());
        assert_eq!(pending, [71;2]);
        a.seal(); b.seal();
        assert!(a.actor_snapshot().is_none());
        assert!(b.actor_snapshot().is_none());
        wa.hit::<1>(); drop(wa); drop(wb);
        let ra = a.actor_snapshot().unwrap();
        let rb = b.actor_snapshot().unwrap();
        assert!(ActorCoverageBank::<2>::new(0,MAP,SESSION).is_none());
        assert!(ActorCoverageBank::<0>::new(1,MAP,SESSION).is_none());
        assert_eq!(a.actor_snapshot(), Some(ra));
        assert_eq!((ra.incarnation, ra.map, ra.session), (1,MAP,SESSION));
        let mut out = [0;2];
        assert_eq!(aggregate_actor_snapshots(&MAP,&SESSION,&[1,2],&[rb,ra],&mut [false;2],&mut out),Some(Snapshot::Complete));
        assert_eq!(out,[2,2]);
        let mut storage_a = [91;2];
        let mut storage_b = [92;2];
        let ra = a.actor_snapshot_into(&mut storage_a).unwrap();
        let rb = b.actor_snapshot_into(&mut storage_b).unwrap();
        let refs = [rb,ra];
        assert_eq!(aggregate_actor_snapshot_refs(&MAP,&SESSION,&[1,2],&refs,&mut [false;2],&mut out),Some(Snapshot::Complete));
        assert_eq!(out,[2,2]);
        assert!(a.admit().is_none() && b.admit().is_none());
    }
}
