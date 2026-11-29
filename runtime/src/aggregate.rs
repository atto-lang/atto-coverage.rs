//! Fixed-size, allocation-free aggregation of sealed actor counter banks.
//! Map and session digests and the exact sorted incarnation roster are supplied
//! by a trusted lifecycle coordinator. This module does not authenticate them
//! or prove that the roster contains every admitted actor.
use crate::{QuiescentBank, Snapshot};

pub type Digest = [u8; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActorSnapshot<const N: usize> {
    pub incarnation: u64,
    pub map: Digest,
    pub session: Digest,
    pub status: Snapshot,
    pub hits: [u32; N],
}

impl<const N: usize> QuiescentBank<N> {
    /// No receipt is published until admission has closed and writers retire.
    /// The owner must bind this bank to the supplied incarnation and digests.
    pub fn actor_snapshot(&self, incarnation: u64, map: Digest, session: Digest)
        -> Option<ActorSnapshot<N>>
    {
        if incarnation == 0 || N == 0 { return None; }
        let mut hits = [0; N];
        let status = self.try_snapshot(&mut hits);
        if status == Snapshot::Pending { return None; }
        Some(ActorSnapshot { incarnation, map, session, status, hits })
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
    if N == 0 || M == 0 || expected.first() == Some(&0) ||
        expected.windows(2).any(|p| p[0] >= p[1]) {
        return None;
    }
    seen.fill(false);
    for receipt in receipts {
        let i = expected.binary_search(&receipt.incarnation).ok()?;
        if seen[i] || &receipt.map != map || &receipt.session != session ||
            receipt.status == Snapshot::Pending ||
            (receipt.status == Snapshot::Saturated) != receipt.hits.contains(&u32::MAX) {
            return None;
        }
        seen[i] = true;
    }
    // Equal roster and receipt cardinalities, with injective membership,
    // imply every expected incarnation has exactly one receipt.
    out.fill(0);
    for receipt in receipts {
        for (dst, src) in out.iter_mut().zip(receipt.hits.iter()) {
            *dst = dst.saturating_add(*src);
        }
    }
    Some(if out.contains(&u32::MAX) { Snapshot::Saturated } else { Snapshot::Complete })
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
        }
        let mut out = [9;2];
        assert_eq!(aggregate_actor_snapshots::<2,0>(&MAP,&SESSION,&[],&[],&mut [],&mut out),None);
        assert_eq!(out,[9;2]);
        let empty = ActorSnapshot { incarnation: 1, map: MAP, session: SESSION, status: Snapshot::Complete, hits: [] };
        assert_eq!(aggregate_actor_snapshots::<0,1>(&MAP,&SESSION,&[1],&[empty],&mut [false],&mut []),None);
    }

    #[test]
    fn real_quiescent_banks_gate_receipts_before_aggregation() {
        let a = QuiescentBank::<2>::new();
        let b = QuiescentBank::<2>::new();
        let wa = a.admit().unwrap();
        let wb = b.admit().unwrap();
        wa.hit::<0>(); wb.hit::<0>(); wb.hit::<1>();
        assert!(a.actor_snapshot(1,MAP,SESSION).is_none());
        a.seal(); b.seal();
        assert!(a.actor_snapshot(1,MAP,SESSION).is_none());
        assert!(b.actor_snapshot(2,MAP,SESSION).is_none());
        wa.hit::<1>(); drop(wa); drop(wb);
        let ra = a.actor_snapshot(1,MAP,SESSION).unwrap();
        let rb = b.actor_snapshot(2,MAP,SESSION).unwrap();
        assert!(a.actor_snapshot(0,MAP,SESSION).is_none());
        let mut out = [0;2];
        assert_eq!(aggregate_actor_snapshots(&MAP,&SESSION,&[1,2],&[rb,ra],&mut [false;2],&mut out),Some(Snapshot::Complete));
        assert_eq!(out,[2,2]);
        assert!(a.admit().is_none() && b.admit().is_none());
    }
}
