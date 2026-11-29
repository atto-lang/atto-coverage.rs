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

#[cfg(test)]
mod tests {
    use super::*;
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
