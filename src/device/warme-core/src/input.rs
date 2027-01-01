use crate::state::{PersistedState, ThermostatMode};
use crate::units::{UnixEpochS, TempMilliC}; 

/// Physical inputs for a 2-button (`+` / `-`) thermostat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    Plus,
    Minus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonConfig {
    pub step_mc: i32,
    pub min_setpoint_mc: i32,
    pub max_setpoint_mc: i32,
    pub override_ttl_s: u64,
}

impl Default for ButtonConfig {
    fn default() -> Self {
        Self {
            step_mc: 500,            // 0.50 C
            min_setpoint_mc: 10_000, // 10.00 C
            max_setpoint_mc: 32_000, // 32.00 C
            override_ttl_s: 3_600,   // 1 hour
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    
}