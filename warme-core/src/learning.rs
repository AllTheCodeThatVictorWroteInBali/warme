/// Compact bucketed learning state (e.g. 24 hourly or 96 15-min slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningBucket {
    /// Exponentially weighted heat-demand score (0..1000).
    pub demand_permille: u16,
    /// Observed recovery rate in milli-C per minute.
    pub recovery_mc_per_min: i16,
    pub samples: u16,
}

#[cfg(test)]
mod tests {

    use super::*;

    
}