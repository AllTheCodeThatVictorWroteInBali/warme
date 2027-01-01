use crate::units::{TempMilliC, HumidityBp, UnixEpochS};
use crate::time::{MonotonicS};
use crate::state::{PersistedState, RelayState, ThermostatMode, PowerBand, SyncPolicy};


/// Inputs handed into `ControlEngine::step` on each wake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickInput {
    pub now_mono: MonotonicS,
    pub now_utc: Option<UnixEpochS>,
    pub wake_reason: WakeReason,
    pub sensors: SensorReading,
    pub power: PowerState,
    pub state: PersistedState,
}

/// Instantaneous readings collected before a control tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SensorReading {
    pub room_temp: TempMilliC,
    pub humidity: Option<HumidityBp>,
    pub captured_at: MonotonicS,
}

/// Battery and thermopile harvester telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerState {
    pub vbat_mv: u16,
    pub band: PowerBand,
    pub pilot_harvesting: bool,
    pub estimated_reserve_j: u32,
    pub sampled_at: MonotonicS,
}

/// Why the MCU woke from deep sleep (or started fresh).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    Boot,
    Timer,
    Button,
    ExternalInterrupt,
}

/// Configuration for control loop, staleness guards, and sleep cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlConfig {
    pub deadband_mc: i32,
    pub min_on_s: u64,
    pub min_off_s: u64,
    pub max_sensor_age_s: u64,
    pub stale_retry_sleep_s: u32,
    pub normal_sleep_s: u32,
    pub reserve_sleep_s: u32,
    pub critical_sleep_s: u32,
}


impl Default for ControlConfig {
    fn default() -> Self {
        Self {
            deadband_mc: 500, // 0.50 C
            min_on_s: 180,
            min_off_s: 180,
            max_sensor_age_s: 300,
            stale_retry_sleep_s: 30,
            normal_sleep_s: 60,
            reserve_sleep_s: 180,
            critical_sleep_s: 600,
        }
    }
}

/// Pure, deterministic thermostat control engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControlEngine {
    pub config: ControlConfig,
}

impl ControlEngine {
    pub const fn new(config: ControlConfig) -> Self {
        Self { config }
    }

    pub fn step(&self, input: TickInput) -> ControlDecision {
        let mut next_state = input.state;
        let mut redraw_display = false;
        let mut relay_cmd = RelayCommand::Hold;

        // 1. Expire temporary overrides once wall-clock UTC passes the deadline.
        if let (Some(override_setpoint), Some(until_utc), Some(now_utc)) = (
            next_state.override_setpoint,
            next_state.override_expires_utc,
            input.now_utc,
        ) {
            if now_utc >= until_utc {
                next_state.override_setpoint = None;
                next_state.override_expires_utc = None;
                next_state.sync_dirty = true;
                redraw_display = true;
                let _ = override_setpoint;
            }
        }

        // Compute elapsed wall-clock seconds only when both input.now_utc and 
        // next_state.last_change_utc are Some, and decide what to do when 
        // either is None:
        let since_relay_change_s = match (input.now_utc, next_state.last_change_utc) {
            (Some(now), Some(last)) => now.0.saturating_sub(last.0),
            // Fail-safe option: hold guards closed until UTC is known (use `u64::MAX` to allow immediate flips).
            _ => 0,
        };

        let effective_target = next_state
            .override_setpoint
            .unwrap_or(next_state.base_setpoint);

        let base_sleep_s = self.sleep_for_band(input.power.band);

        // 2. Stale-sensor guard: hold relay state and wake sooner to retry.
        let sensor_age_s = input.now_mono.elapsed_since(input.sensors.captured_at);
        if sensor_age_s > self.config.max_sensor_age_s {
            return ControlDecision {
                next_state,
                relay_cmd: RelayCommand::Hold,
                sync: self.sync_policy(input.power.band, next_state.sync_dirty),
                sleep_for_s: base_sleep_s.min(self.config.stale_retry_sleep_s),
                redraw_display,
            };
        }

        let room_mc = input.sensors.room_temp.0;
        let target_mc = effective_target.0;


        match next_state.mode {
            ThermostatMode::Off => {
                if next_state.relay == RelayState::Closed {
                    relay_cmd = RelayCommand::DeEnergizeHeat;
                    next_state.relay = RelayState::Open;
                    if let Some(now_utc) = input.now_utc {
                        next_state.last_change_utc = Some(now_utc);
                    }
                    next_state.sync_dirty = true;
                    redraw_display = true;
                }
            }
            ThermostatMode::Heat | ThermostatMode::Override => {
                let turn_on_threshold = target_mc - self.config.deadband_mc;
                let turn_off_threshold = target_mc + self.config.deadband_mc;

                match next_state.relay {
                    RelayState::Open | RelayState::Unknown => {
                        if room_mc <= turn_on_threshold
                            && since_relay_change_s >= self.config.min_off_s
                        {
                            relay_cmd = RelayCommand::EnergizeHeat;
                            next_state.relay = RelayState::Closed;
                            if let Some(now_utc) = input.now_utc {
                                next_state.last_change_utc = Some(now_utc);
                            }
                            next_state.sync_dirty = true;
                            redraw_display = true;
                        }
                    }
                    RelayState::Closed => {
                        if room_mc >= turn_off_threshold
                            && since_relay_change_s >= self.config.min_on_s
                        {
                            relay_cmd = RelayCommand::DeEnergizeHeat;
                            next_state.relay = RelayState::Open;
                            if let Some(now_utc) = input.now_utc {
                                next_state.last_change_utc = Some(now_utc);
                            }   
                            next_state.sync_dirty = true;
                            redraw_display = true;
                        }
                    }
                }
            }
        }

        // 4. Gate radio sync by power band.
        let sync = self.sync_policy(input.power.band, next_state.sync_dirty);

        ControlDecision {
            next_state,
            relay_cmd,
            sync,
            sleep_for_s: base_sleep_s,
            redraw_display,
        }
    }

    const fn sleep_for_band(&self, band: PowerBand) -> u32 {
        match band {
            PowerBand::Healthy => self.config.normal_sleep_s,
            PowerBand::Reserve => self.config.reserve_sleep_s,
            PowerBand::Critical => self.config.critical_sleep_s,
        }
    }

    const fn sync_policy(&self, band: PowerBand, dirty: bool) -> SyncPolicy {
        match band {
            PowerBand::Critical => SyncPolicy::Skip,
            PowerBand::Reserve => {
                if dirty {
                    SyncPolicy::Opportunistic
                } else {
                    SyncPolicy::Skip
                }
            }
            PowerBand::Healthy => {
                if dirty {
                    SyncPolicy::Opportunistic
                } else {
                    SyncPolicy::Skip
                }
            }
        }
    }
}

/// Desired relay transition after applying deadband and minimum-on/off guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayCommand {
    Hold,
    EnergizeHeat,
    DeEnergizeHeat,
}



/// Output produced by `ControlEngine::step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlDecision {
    pub next_state: PersistedState,
    pub relay_cmd: RelayCommand,
    pub sync: SyncPolicy,
    pub sleep_for_s: u32,
    pub redraw_display: bool,
}

#[cfg(test)]
mod tests {

    use super::*;
    
    fn base_state() -> PersistedState {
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

    fn base_sensors(temp_mc: i32, captured_at: MonotonicS) -> SensorReading {
        SensorReading {
            room_temp: TempMilliC(temp_mc),
            humidity: Some(HumidityBp(4_500)),
            captured_at,
        }
    }

    fn base_power(band: PowerBand, sampled_at: MonotonicS) -> PowerState {
        PowerState {
            vbat_mv: 3_950,
            band,
            pilot_harvesting: true,
            estimated_reserve_j: 5_000,
            sampled_at,
        }
    }

    fn make_input(
        now_mono: MonotonicS,
        now_utc: Option<UnixEpochS>,
        temp_mc: i32,
        band: PowerBand,
        state: PersistedState,
    ) -> TickInput {
        TickInput {
            now_mono,
            now_utc,
            wake_reason: WakeReason::Timer,
            sensors: base_sensors(temp_mc, now_mono),
            power: base_power(band, now_mono),
            state,
        }
    }


    #[test]
    fn cold_room_energizes_heat_and_marks_dirty() {
        let engine = ControlEngine::new(ControlConfig::default());
        let state = base_state();
        let input = make_input(
            MonotonicS(1_000),
            Some(UnixEpochS(1_700_000_000)),
            19_500, // 1.50 C below 21.00 C setpoint
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::EnergizeHeat);
        assert_eq!(out.next_state.relay, RelayState::Closed);
        assert_eq!(
            out.next_state.last_change_utc,
            Some(UnixEpochS(1_700_000_000))
        );
        assert!(out.next_state.sync_dirty);
        assert!(out.redraw_display);
        assert_eq!(out.sync, SyncPolicy::Opportunistic);
        assert_eq!(out.sleep_for_s, engine.config.normal_sleep_s);
    }

    #[test]
    fn min_on_guard_blocks_early_shutoff() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(1_700_000_000)); // 60s before 1_700_000_060

        let input = make_input(
            MonotonicS(1_060),
            Some(UnixEpochS(1_700_000_060)),
            22_500,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::Hold);
        assert_eq!(out.next_state.relay, RelayState::Closed);
    }

    #[test]
    fn min_off_guard_blocks_early_re_energize() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.relay = RelayState::Open;
        state.last_change_utc = Some(UnixEpochS(1_700_000_000)); // 90s before 1_700_000_090

        let input = make_input(
            MonotonicS(1_090),
            Some(UnixEpochS(1_700_000_090)),
            19_000,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::Hold);
        assert_eq!(out.next_state.relay, RelayState::Open);
    }

    #[test]
    fn deadband_prevents_chatter_around_setpoint() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(100));

        // 21.30 C is inside [20.50, 21.50] deadband around 21.00 C.
        let input = make_input(
            MonotonicS(1_000),
            Some(UnixEpochS(1_700_000_900)),
            21_300,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::Hold);
        assert_eq!(out.next_state.relay, RelayState::Closed);
        assert!(!out.redraw_display);
    }

    #[test]
    fn off_mode_de_energizes_closed_relay_after_min_off() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.mode = ThermostatMode::Off;
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(100));

        let input = make_input(
            MonotonicS(1_000),
            Some(UnixEpochS(1_700_000_900)),
            20_000,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::DeEnergizeHeat);
        assert_eq!(out.next_state.relay, RelayState::Open);
        assert!(out.next_state.sync_dirty);
        assert!(out.redraw_display);
    }

     #[test]
    fn expired_override_clears_and_marks_dirty() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.mode = ThermostatMode::Override;
        state.override_setpoint = Some(TempMilliC(23_000));
        state.override_expires_utc = Some(UnixEpochS(1_700_003_600));

        let input = make_input(
            MonotonicS(5_000),
            Some(UnixEpochS(1_700_003_600)),
            21_000,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.next_state.override_setpoint, None);
        assert_eq!(out.next_state.override_expires_utc, None);
        assert!(out.next_state.sync_dirty);
        assert!(out.redraw_display);
    }

    #[test]
    fn missing_utc_keeps_override_until_clock_recovers() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.mode = ThermostatMode::Override;
        state.override_setpoint = Some(TempMilliC(23_000));
        state.override_expires_utc = Some(UnixEpochS(1_700_003_600));

        let input = make_input(MonotonicS(5_000), None, 21_000, PowerBand::Healthy, state);

        let out = engine.step(input);

        assert_eq!(out.next_state.override_setpoint, Some(TempMilliC(23_000)));
        assert_eq!(out.next_state.override_expires_utc, Some(UnixEpochS(1_700_003_600)));
    }

    #[test]
    fn stale_sensor_holds_relay_and_clamps_sleep() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(100));

        let mut input = make_input(
            MonotonicS(2_000),
            Some(UnixEpochS(1_700_001_900)),
            25_000,
            PowerBand::Healthy,
            state,
        );
        input.sensors.captured_at = MonotonicS(1_000); // 1000s old > 300s max

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::Hold);
        assert_eq!(out.next_state.relay, RelayState::Closed);
        assert_eq!(out.sleep_for_s, engine.config.stale_retry_sleep_s);
    }

    #[test]
    fn critical_power_suppresses_sync_and_extends_sleep() {
        let engine = ControlEngine::new(ControlConfig::default());
        let mut state = base_state();
        state.sync_dirty = true;

        let input = make_input(
            MonotonicS(1_000),
            Some(UnixEpochS(1_700_000_000)),
            21_000,
            PowerBand::Critical,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.sync, SyncPolicy::Skip);
        assert_eq!(out.sleep_for_s, engine.config.critical_sleep_s);
    }

    #[test]
    fn reserve_power_scales_sleep_cadence() {
        let engine = ControlEngine::new(ControlConfig::default());
        let state = base_state();

        let input = make_input(
            MonotonicS(1_000),
            Some(UnixEpochS(1_700_000_000)),
            21_000,
            PowerBand::Reserve,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.sleep_for_s, engine.config.reserve_sleep_s);
    }

    #[test]
    fn off_mode_opens_closed_relay_immediately_ignoring_min_on() {
        let config = ControlConfig {
            min_on_s: 300,
            min_off_s: 300,
            ..ControlConfig::default()
        };
        let engine = ControlEngine::new(config);

        let mut state = base_state();
        state.mode = ThermostatMode::Off;
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(1_700_000_000));

        // Only 10s after turn-on (well short of min_on_s), Off still opens immediately.
        let input = make_input(
            MonotonicS(1_010),
            Some(UnixEpochS(1_700_000_010)),
            18_000,
            PowerBand::Healthy,
            state,
        );

        let out = engine.step(input);

        assert_eq!(out.relay_cmd, RelayCommand::DeEnergizeHeat);
        assert_eq!(out.next_state.relay, RelayState::Open);
        assert!(out.next_state.sync_dirty);
        assert!(out.redraw_display);
    }

    #[test]
    fn min_off_still_blocks_immediate_reclose_after_off_shutoff() {
        let config = ControlConfig {
            min_on_s: 300,
            min_off_s: 300,
            ..ControlConfig::default()
        };
        let engine = ControlEngine::new(config);

        let mut state = base_state();
        state.mode = ThermostatMode::Off;
        state.relay = RelayState::Closed;
        state.last_change_utc = Some(UnixEpochS(1_700_000_000));

        let shutoff = engine.step(make_input(
            MonotonicS(1_010),
            Some(UnixEpochS(1_700_000_010)),
            18_000,
            PowerBand::Healthy,
            state,
        ));
        assert_eq!(shutoff.next_state.relay, RelayState::Open);

        // User/cloud switches back to Heat 30s later (before min_off_s = 300s).
        let mut heat_state = shutoff.next_state;
        heat_state.mode = ThermostatMode::Heat;
        let early = engine.step(make_input(
            MonotonicS(1_040),
            Some(UnixEpochS(1_700_000_040)),
            18_000,
            PowerBand::Healthy,
            heat_state,
        ));
        assert_eq!(early.next_state.relay, RelayState::Open);

        // Once min_off_s has elapsed, heating can close again.
        let later = engine.step(make_input(
            MonotonicS(1_315),
            Some(UnixEpochS(1_700_000_315)),
            18_000,
            PowerBand::Healthy,
            early.next_state,
        ));
        assert_eq!(later.next_state.relay, RelayState::Closed);
    }
    
}