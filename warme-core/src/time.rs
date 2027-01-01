
/* TIME CONSTANTS */
/// Monotonic time since boot/wake origin (never jumps backward on time sync).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct MonotonicS(pub u64);

impl MonotonicS {
    pub const fn elapsed_since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    pub const fn checked_add_s(self, delta_s: u64) -> Self {
        Self(self.0.saturating_add(delta_s))
    }
}


#[cfg(test)]
mod tests {

    use super::*;

     #[test]
    fn monotonic_helpers_saturate_and_order() {
        let t0 = MonotonicS(500);
        let t1 = MonotonicS(560);

        assert_eq!(t1.elapsed_since(t0), 60);
        assert_eq!(t0.elapsed_since(t1), 0);
        assert_eq!(t0.checked_add_s(120), MonotonicS(620));
        assert!(t1 > t0);
    }

        #[test]
    fn monotonic_elapsed_saturates_on_skew() {
        let t0 = MonotonicS(500);
        let t1 = MonotonicS(560);
        assert_eq!(t1.elapsed_since(t0), 60);
        assert_eq!(t0.elapsed_since(t1), 0);
        assert_eq!(t0.checked_add_s(120), MonotonicS(620));
    }
}