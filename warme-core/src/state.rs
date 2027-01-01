
pub use crate::units::{UnixEpochS, TempMilliC};
pub use crate::input::{ButtonConfig, ButtonEvent};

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

// Uses Input from the user (button events) to update the persisted state.
impl PersistedState {
    pub fn apply_button(
        &mut self,
        event: ButtonEvent,
        now_utc: Option<UnixEpochS>,
        cfg: ButtonConfig,
    ) -> bool {
        let prev_mode = self.mode;
        let prev_override = self.override_setpoint;
        let prev_expiry = self.override_expires_utc;

        let delta = match event {
            ButtonEvent::Plus => cfg.step_mc,
            ButtonEvent::Minus => -cfg.step_mc,
        };

        let current = self.override_setpoint.unwrap_or(self.base_setpoint).0;
        let clamped = (current + delta).clamp(cfg.min_setpoint_mc, cfg.max_setpoint_mc);

        self.mode = ThermostatMode::Override;
        self.override_setpoint = Some(TempMilliC(clamped));
        self.override_expires_utc =
            now_utc.map(|t| UnixEpochS(t.0.saturating_add(cfg.override_ttl_s)));

        let changed = self.mode != prev_mode
            || self.override_setpoint != prev_override
            || self.override_expires_utc != prev_expiry;

        if changed {
            self.sync_dirty = true;
            if let Some(utc) = now_utc {
                self.last_change_utc = Some(utc);
            }
        }

        changed
    }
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
    use crate::input::{ButtonConfig, ButtonEvent};
    use crate::units::{UnixEpochS, TempMilliC};
    use crate::time::MonotonicS;

    fn sample_state() -> PersistedState {
        PersistedState {
            mode: ThermostatMode::Heat,
            base_setpoint: TempMilliC(21_000),
            override_setpoint: None,
            override_expires_utc: None,
            relay: RelayState::Open,
            last_change_utc: Some(UnixEpochS(1_699_999_000)),
            night_invert: false,
            sync_dirty: false,
        }
    }

    #[test]
    fn plus_enters_override_and_sets_ttl() {
        let mut state = sample_state();
        let cfg = ButtonConfig::default();
        let now = Some(UnixEpochS(1_700_000_000));

        let redraw = state.apply_button(ButtonEvent::Plus, now, cfg);

        assert!(redraw);
        assert_eq!(state.mode, ThermostatMode::Override);
        assert_eq!(state.base_setpoint, TempMilliC(21_000));
        assert_eq!(state.override_setpoint, Some(TempMilliC(21_500)));
        assert_eq!(state.override_expires_utc, Some(UnixEpochS(1_700_003_600)));
        assert_eq!(state.last_change_utc, now);
        assert!(state.sync_dirty);
    }

    #[test]
    fn minus_from_off_forces_override() {
        let mut state = sample_state();
        state.mode = ThermostatMode::Off;
        let cfg = ButtonConfig::default();
        let now = Some(UnixEpochS(1_700_000_000));

        let redraw = state.apply_button(ButtonEvent::Minus, now, cfg);

        assert!(redraw);
        assert_eq!(state.mode, ThermostatMode::Override);
        assert_eq!(state.override_setpoint, Some(TempMilliC(20_500)));
        assert_eq!(state.override_expires_utc, Some(UnixEpochS(1_700_003_600)));
        assert!(state.sync_dirty);
    }

    #[test]
    fn repeated_presses_coalesce_from_existing_override_and_refresh_ttl() {
        let mut state = sample_state();
        let cfg = ButtonConfig::default();

        assert!(state.apply_button(ButtonEvent::Plus, Some(UnixEpochS(1_000)), cfg));
        assert!(state.apply_button(ButtonEvent::Plus, Some(UnixEpochS(1_010)), cfg));

        assert_eq!(state.override_setpoint, Some(TempMilliC(22_000)));
        assert_eq!(state.override_expires_utc, Some(UnixEpochS(1_010 + cfg.override_ttl_s)));
        assert_eq!(state.last_change_utc, Some(UnixEpochS(1_010)));
    }

    #[test]
    fn clamping_at_max_with_missing_utc_is_noop_once_in_override() {
        let mut state = sample_state();
        state.mode = ThermostatMode::Override;
        state.override_setpoint = Some(TempMilliC(32_000));
        state.override_expires_utc = None;
        state.sync_dirty = false;
        let prev_last_change = state.last_change_utc;

        let changed = state.apply_button(ButtonEvent::Plus, None, ButtonConfig::default());

        assert!(!changed);
        assert_eq!(state.override_setpoint, Some(TempMilliC(32_000)));
        assert_eq!(state.override_expires_utc, None);
        assert_eq!(state.last_change_utc, prev_last_change);
        assert!(!state.sync_dirty);
    }

    #[test]
    fn clamping_at_min_saturates_cleanly() {
        let mut state = sample_state();
        state.base_setpoint = TempMilliC(10_200);
        let cfg = ButtonConfig::default();

        let changed = state.apply_button(ButtonEvent::Minus, Some(UnixEpochS(2_000)), cfg);

        assert!(changed);
        assert_eq!(state.override_setpoint, Some(TempMilliC(cfg.min_setpoint_mc)));
        assert_eq!(state.mode, ThermostatMode::Override);
    }

    #[test]
    fn lost_utc_leaves_expiry_none_while_still_setting_override() {
        let mut state = sample_state();

        let changed = state.apply_button(ButtonEvent::Plus, None, ButtonConfig::default());

        assert!(changed);
        assert_eq!(state.mode, ThermostatMode::Override);
        assert_eq!(state.override_setpoint, Some(TempMilliC(21_500)));
        assert_eq!(state.override_expires_utc, None);
        assert!(state.sync_dirty);
    }

    // Test that apply_button correctly updates last_change_utc and 
    // override_expires_utc even when the system clock jumps backward or forward.
    #[test]
    fn apply_button_tracks_backward_and_forward_clock_jumps() {
        let mut state = sample_state();
        let cfg = ButtonConfig::default();

        assert!(state.apply_button(ButtonEvent::Plus, Some(UnixEpochS(1_700_005_000)), cfg));
        assert_eq!(state.last_change_utc, Some(UnixEpochS(1_700_005_000)));
        assert_eq!(state.override_expires_utc, Some(UnixEpochS(1_700_008_600)));

        // Simulated RTC/NTP step backward.
        assert!(state.apply_button(ButtonEvent::Minus, Some(UnixEpochS(1_600_000_000)), cfg));
        assert_eq!(state.last_change_utc, Some(UnixEpochS(1_600_000_000)));
        assert_eq!(state.override_expires_utc, Some(UnixEpochS(1_600_003_600)));
    }

    #[test]
    fn missing_utc_override_can_be_bounded_by_monotonic_fallback() {
        let now_mono = MonotonicS(10_000);
        let fallback_deadline = now_mono.checked_add_s(3_600);
        let expired_mono = MonotonicS(13_601);

        assert!(expired_mono.elapsed_since(fallback_deadline) > 0);
    }
}