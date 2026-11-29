#![no_std]
#![forbid(unsafe_code)]
//! Allocation-free counter primitives for targets with 32-bit atomics.
//! The compiler reserves one bank per chosen ownership domain. Export only
//! after all writers have quiesced. MAX is a conservative loss sentinel.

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
