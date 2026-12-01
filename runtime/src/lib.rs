#![no_std]
#![forbid(unsafe_code)]
//! Allocation-free counter primitives for targets with 32-bit atomics.
//! The compiler reserves one bank per chosen ownership domain. Export only
//! after all writers have quiesced. MAX is a conservative loss sentinel.

pub mod aggregate;

use core::sync::atomic::{AtomicU32, Ordering};

pub struct Counter(AtomicU32);

impl Default for Counter {
    fn default() -> Self { Self::new() }
}

impl Counter {
    pub const fn new() -> Self { Self(AtomicU32::new(0)) }
    #[inline]
    pub fn hit(&self) {
        let _ = self.0.fetch_update(Ordering::Relaxed, Ordering::Relaxed,
            |n| if n == u32::MAX { None } else { Some(n + 1) });
    }
    pub fn snapshot_after_quiescence(&self) -> Option<u32> {
        let n = self.0.load(Ordering::Relaxed);
        if n == u32::MAX { None } else { Some(n) }
    }
}

/// Statically sized counter bank for AOT lowering. The compiler selects N
/// and each constant probe index at compile time. No heap, JIT, or collector
/// dependency. Reserve one instance per selected ownership domain.
pub struct Bank<const N: usize> {
    counters: [Counter; N],
}
impl<const N: usize> Default for Bank<N> {
    fn default() -> Self { Self::new() }
}
impl<const N: usize> Bank<N> {
    pub const fn new() -> Self {
        Self { counters: [const { Counter::new() }; N] }
    }
    #[inline]
    pub fn hit<const I: usize>(&self) {
        const { assert!(I < N, "coverage probe outside static bank"); }
        self.counters[I].hit();
    }
    /// Call only after all writers have quiesced. The caller owns the output
    /// buffer. Returns false if any counter saturated; preserve MAX as a loss
    /// sentinel so the host cannot treat this as a complete run.
    pub fn snapshot_after_quiescence(&self, out: &mut [u32; N]) -> bool {
        let mut complete = true;
        for (dst, counter) in out.iter_mut().zip(self.counters.iter()) {
            *dst = match counter.snapshot_after_quiescence() {
                Some(n) => n,
                None => { complete = false; u32::MAX }
            };
        }
        complete
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aot_bank_uses_fixed_storage_and_loss_sentinel() {
        let bank=Bank::<3>::new();
        bank.hit::<0>();
        bank.hit::<2>();
        bank.hit::<2>();
        let mut out=[0;3];
        assert!(bank.snapshot_after_quiescence(&mut out));
        assert_eq!(out,[1,0,2]);
        bank.counters[1].0.store(u32::MAX,Ordering::Relaxed);
        assert!(!bank.snapshot_after_quiescence(&mut out));
        assert_eq!(out,[1,u32::MAX,2]);
        assert_eq!(core::mem::size_of_val(&bank),3*core::mem::size_of::<Counter>());
    }
    #[test]
    fn counts_and_saturates() {
        let c = Counter::new();
        c.hit();
        c.hit();
        assert_eq!(c.snapshot_after_quiescence(), Some(2));
        c.0.store(u32::MAX - 1, Ordering::Relaxed);
        c.hit();
        c.hit();
        assert_eq!(c.snapshot_after_quiescence(), None);
    }
}

/// Single-use coverage bank with explicit writer admission and retirement.
/// The high bit closes admission; low bits count active writer leases.
/// All successful state RMWs are AcqRel, chaining retirement publication.
/// A successful snapshot observes sealed+zero via Acquire before reading
/// relaxed counters. No reopen/reset; a leaked lease prevents export.
/// CAS loops are lock-free on supported targets, not a bounded WCET claim.
pub struct QuiescentBank<const N: usize> {
    state: AtomicU32,
    bank: Bank<N>,
}

const SEALED: u32 = 1 << 31;
const MAX_WRITERS: u32 = SEALED - 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Snapshot {
    /// No output has been written.
    Pending,
    Complete,
    /// Output includes at least one MAX loss sentinel.
    Saturated,
}

/// A non-copying writer lease. Its borrow keeps the bank alive, and
/// retirement happens only after all references to the lease are gone.
#[must_use = "retain the writer lease while recording coverage"]
pub struct Writer<'a, const N: usize> {
    bank: &'a QuiescentBank<N>,
}

impl<const N: usize> Default for QuiescentBank<N> {
    fn default() -> Self { Self::new() }
}
impl<const N: usize> QuiescentBank<N> {
    pub const fn new() -> Self {
        Self { state: AtomicU32::new(0), bank: Bank::new() }
    }

    /// Acquire admission atomically with respect to seal. A full writer
    /// count also rejects admission rather than wrapping into the seal bit.
    pub fn admit(&self) -> Option<Writer<'_, N>> {
        self.state.fetch_update(Ordering::AcqRel, Ordering::Relaxed, |s| {
            if s & SEALED != 0 || s == MAX_WRITERS { None } else { Some(s + 1) }
        }).ok()?;
        Some(Writer { bank: self })
    }

    /// Idempotent close of admission. Existing leases may finish normally.
    pub fn seal(&self) {
        self.state.fetch_or(SEALED, Ordering::AcqRel);
    }

    /// Nonblocking readiness check, followed by an O(N) immutable snapshot.
    /// Never touch the caller's buffer while an admitted writer is active.
    pub fn try_snapshot(&self, out: &mut [u32; N]) -> Snapshot {
        if self.state.load(Ordering::Acquire) != SEALED {
            return Snapshot::Pending;
        }
        if self.bank.snapshot_after_quiescence(out) {
            Snapshot::Complete
        } else {
            Snapshot::Saturated
        }
    }
}

impl<const N: usize> Writer<'_, N> {
    #[inline]
    pub fn hit<const I: usize>(&self) {
        self.bank.bank.hit::<I>();
    }
}

impl<const N: usize> Drop for Writer<'_, N> {
    fn drop(&mut self) {
        self.bank.state.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod quiescent_tests {
    extern crate std;
    use super::*;

    #[test]
    fn sealed_bank_drains_before_snapshot() {
        let bank = QuiescentBank::<2>::new();
        let mut out = [99; 2];
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
        let writer = bank.admit().unwrap();
        writer.hit::<0>();
        bank.seal();
        bank.seal();
        assert!(bank.admit().is_none());
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
        assert_eq!(out, [99; 2]);
        writer.hit::<1>();
        drop(writer);
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Complete);
        assert_eq!(out, [1, 1]);
        assert!(bank.admit().is_none());
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Complete);
    }

    #[test]
    fn empty_and_saturated_and_full_admission() {
        let empty = QuiescentBank::<1>::new();
        let mut out = [99];
        empty.seal();
        assert_eq!(empty.try_snapshot(&mut out), Snapshot::Complete);
        assert_eq!(out, [0]);
        let bank = QuiescentBank::<1>::new();
        bank.state.store(MAX_WRITERS, Ordering::Relaxed);
        assert!(bank.admit().is_none());
        assert_eq!(bank.state.load(Ordering::Relaxed), MAX_WRITERS);
        bank.state.store(0, Ordering::Relaxed);
        bank.bank.counters[0].0.store(u32::MAX - 1, Ordering::Relaxed);
        let writer = bank.admit().unwrap();
        writer.hit::<0>();
        writer.hit::<0>();
        drop(writer);
        bank.seal();
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Saturated);
        assert_eq!(out, [u32::MAX]);
    }

    #[test]
    fn early_retirement_and_repeated_snapshots() {
        let bank = QuiescentBank::<2>::new();
        let empty = bank.admit().unwrap();
        let partial = bank.admit().unwrap();
        let last = bank.admit().unwrap();
        drop(empty);
        partial.hit::<0>();
        drop(partial);
        bank.seal();
        let mut out = [71, 83];
        for _ in 0..3 {
            assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
            assert_eq!(out, [71, 83]);
        }
        last.hit::<1>();
        drop(last);
        for _ in 0..3 {
            assert_eq!(bank.try_snapshot(&mut out), Snapshot::Complete);
            assert_eq!(out, [1, 1]);
            out = [0, 0];
        }
        assert!(bank.admit().is_none());
    }

    #[test]
    fn forgotten_lease_never_qualifies_a_snapshot() {
        let bank = QuiescentBank::<1>::new();
        let lease = bank.admit().unwrap();
        lease.hit::<0>();
        core::mem::forget(lease);
        bank.seal();
        let mut out = [19];
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
        assert_eq!(out, [19]);
        assert!(bank.admit().is_none());
    }

    #[test]
    fn zero_site_bank_still_requires_writer_retirement() {
        let bank = QuiescentBank::<0>::new();
        let lease = bank.admit().unwrap();
        bank.seal();
        let mut out = [];
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
        drop(lease);
        assert_eq!(bank.try_snapshot(&mut out), Snapshot::Complete);
    }

    // Enumerate all legal sequential linearizations for two single-use leases,
    // each with zero, one, or two hits, with seal at any point. Replaying each
    // prefix against the actual API is a refinement regression, not a weak
    // memory model or scheduler fairness proof.
    #[test]
    fn exhaustive_two_writer_linearizations() {
        #[derive(Clone, Copy)]
        enum Action { Admit(usize), Hit(usize), Retire(usize), Seal }

        fn replay(trace: &[Action], initial: u32) {
            let bank = QuiescentBank::<1>::new();
            bank.bank.counters[0].0.store(initial, Ordering::Relaxed);
            let mut writers: [Option<Writer<'_, 1>>; 2] = [None, None];
            let mut live = 0u32;
            let mut closed = false;
            let mut hits = 0u64;
            for action in trace {
                match *action {
                    Action::Admit(i) => {
                        assert!(writers[i].is_none());
                        writers[i] = Some(bank.admit().expect("legal admission"));
                        live += 1;
                    }
                    Action::Hit(i) => {
                        writers[i].as_ref().expect("live lease").hit::<0>();
                        hits += 1;
                    }
                    Action::Retire(i) => {
                        drop(writers[i].take().expect("live lease"));
                        live -= 1;
                    }
                    Action::Seal => {
                        bank.seal();
                        bank.seal();
                        closed = true;
                    }
                }
            }
            let expected_word = live | if closed { SEALED } else { 0 };
            assert_eq!(bank.state.load(Ordering::Relaxed), expected_word);
            let expected = (u64::from(initial) + hits).min(u64::from(u32::MAX)) as u32;
            for _ in 0..2 {
                let mut out = [71];
                let status = bank.try_snapshot(&mut out);
                if !closed || live != 0 {
                    assert_eq!(status, Snapshot::Pending);
                    assert_eq!(out, [71]);
                } else {
                    assert_eq!(out, [expected]);
                    assert_eq!(status, if expected == u32::MAX {
                        Snapshot::Saturated
                    } else { Snapshot::Complete });
                }
            }
            if closed { assert!(bank.admit().is_none()); }
        }

        fn walk(phase: [u8; 2], closed: bool, trace: &mut self::std::vec::Vec<Action>,
                prefixes: &mut usize) {
            *prefixes += 1;
            for initial in [0, u32::MAX - 2, u32::MAX] {
                replay(trace, initial);
            }
            for i in 0..2 {
                let mut next = phase;
                if phase[i] == 0 && !closed {
                    next[i] = 1;
                    trace.push(Action::Admit(i));
                    walk(next, closed, trace, prefixes);
                    trace.pop();
                }
                if matches!(phase[i], 1 | 2) {
                    next[i] = phase[i] + 1;
                    trace.push(Action::Hit(i));
                    walk(next, closed, trace, prefixes);
                    trace.pop();
                }
                if matches!(phase[i], 1..=3) {
                    next[i] = 4;
                    trace.push(Action::Retire(i));
                    walk(next, closed, trace, prefixes);
                    trace.pop();
                }
            }
            if !closed {
                trace.push(Action::Seal);
                walk(phase, true, trace, prefixes);
                trace.pop();
            }
        }

        let mut prefixes = 0;
        walk([0, 0], false, &mut self::std::vec::Vec::new(), &mut prefixes);
        assert_eq!(prefixes, 2788);
    }

    // Unlike the seal-before-retire race, this exercises the retirement
    // RMW -> seal RMW -> snapshot Acquire chain. The observer only polls
    // the packed state with Relaxed loads and does not join either writer
    // until after checking the snapshot. The gate points observer->writers.
    // This is a native regression, not an exhaustive weak-memory proof.
    #[test]
    fn retired_writers_publish_through_later_seal_before_join() {
        use self::std::thread;
        use self::std::time::{Duration, Instant};
        for _ in 0..32 {
            let bank = QuiescentBank::<3>::new();
            let go = AtomicU32::new(0);
            thread::scope(|scope| {
                for i in 0..2 {
                    let bank = &bank;
                    let go = &go;
                    scope.spawn(move || {
                        let writer = bank.admit().expect("open bank");
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while go.load(Ordering::Acquire) == 0 {
                            assert!(Instant::now() < deadline, "writer gate timeout");
                            thread::yield_now();
                        }
                        for _ in 0..64 {
                            writer.hit::<0>();
                            if i == 0 { writer.hit::<1>(); } else { writer.hit::<2>(); }
                        }
                        drop(writer);
                    });
                }
                let deadline = Instant::now() + Duration::from_secs(10);
                while bank.state.load(Ordering::Relaxed) != 2 {
                    if Instant::now() >= deadline {
                        go.store(1, Ordering::Release);
                        panic!("writer admission timeout");
                    }
                    thread::yield_now();
                }
                go.store(1, Ordering::Release);
                let deadline = Instant::now() + Duration::from_secs(10);
                while bank.state.load(Ordering::Relaxed) != 0 {
                    assert!(Instant::now() < deadline, "writer retirement timeout");
                    thread::yield_now();
                }
                let mut out = [71; 3];
                assert_eq!(bank.try_snapshot(&mut out), Snapshot::Pending);
                assert_eq!(out, [71; 3]);
                bank.seal();
                bank.seal();
                assert_eq!(bank.try_snapshot(&mut out), Snapshot::Complete);
                assert_eq!(out, [128, 64, 64]);
                assert!(bank.admit().is_none());
            });
        }
    }

    #[test]
    fn concurrent_writers_publish_before_join() {
        use self::std::sync::Barrier;
        use self::std::thread;
        for round in 0..32 {
            let bank = QuiescentBank::<2>::new();
            let barrier = Barrier::new(5);
            let release = AtomicU32::new(0);
            let admitted = AtomicU32::new(0);
            let mut observed = [0; 2];
            thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        barrier.wait();
                        if let Some(writer) = bank.admit() {
                            admitted.fetch_add(1, Ordering::Relaxed);
                            for _ in 0..100 { writer.hit::<0>(); }
                            while release.load(Ordering::Acquire) == 0 { thread::yield_now(); }
                            writer.hit::<1>();
                        }
                    });
                }
                barrier.wait();
                if round % 2 == 0 {
                    while admitted.load(Ordering::Relaxed) == 0 { thread::yield_now(); }
                }
                bank.seal();
                release.store(1, Ordering::Release);
                assert!(bank.admit().is_none());
                while bank.try_snapshot(&mut observed) == Snapshot::Pending { thread::yield_now(); }
            });
            let n = admitted.load(Ordering::Relaxed);
            assert_eq!(observed, [100 * n, n]);
            let mut after = [0; 2];
            assert_eq!(bank.try_snapshot(&mut after), Snapshot::Complete);
            assert_eq!(after, observed);
        }
    }
}

pub mod actor_aggregate;
