use crate::units::{TempMilliC};
use crate::state::{ThermostatMode, PowerBand};

/// Summary view-model for `DisplayRenderer` (kept small for golden-image tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayModel {
    pub current_temp: TempMilliC,
    pub target_temp: TempMilliC,
    pub mode: ThermostatMode,
    pub heating_active: bool,
    pub power_band: PowerBand,
    pub pilot_harvesting: bool,
    pub inverted: bool,
}

#[cfg(test)]
mod tests {

    use super::*;

    
}