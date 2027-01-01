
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


