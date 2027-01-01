
pub use crate::units::UnixEpochS;
pub use crate::units::TempMilliC;

/// Persisted state kept across deep sleeps (RTC slow RAM / NVS snapshot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedState {
    pub mode: ThermostatMode,
    pub base_setpoint: TempMilliC,
    pub override_setpoint: Option<TempMilliC>,
    pub override_expires_utc: Option<UnixEpochS>,
    pub relay: RelayState,
    /// Wall-clock timestamp of the last persisted state or relay change.
    pub last_change_utc: Option<UnixEpochS>,
    pub night_invert: bool,
    pub sync_dirty: bool,
}

/// User-selected operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermostatMode {
    Off,
    Heat,
    /// Temporary manual setpoint override until `override_until_epoch_s`.
    Override,
}

/// Coarse energy-reserve bands derived from VBAT / harvester state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PowerBand {
    /// Normal harvesting and Wi-Fi burst headroom.
    Healthy,
    /// Conserve radio bursts; keep control and display working.
    Reserve,
    /// Protect the cell: no Wi-Fi, minimal display updates, strict relay guard.
    Critical,
}

/// Physical state of the 2-wire millivolt latching relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayState {
    Open,
    Closed,
    Unknown,
}

/// Radio sync policy for the current wake cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPolicy {
    Skip,
    /// Send compact telemetry/state if dirty or heartbeat elapsed.
    Opportunistic,
    /// Force a sync (e.g., user-initiated pairing or critical alert).
    Immediate,
}

#[cfg(test)]
mod tests {

    use super::*;

    
}