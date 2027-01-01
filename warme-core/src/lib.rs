#![no_std]

/// Why the MCU woke from deep sleep (or started fresh).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    Boot,
    Timer,
    Button,
    ExternalInterrupt,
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

/// User-selected operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermostatMode {
    Off,
    Heat,
    /// Temporary manual setpoint override until `override_until_epoch_s`.
    Override,
}

/// Physical state of the 2-wire millivolt latching relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayState {
    Open,
    Closed,
    Unknown,
}

/// Fixed-point temperature in hundredths of a degree Celsius (e.g. 2150 = 21.50 C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TempMilliC(pub i32);

/// Fixed-point relative humidity in hundredths of a percent (e.g. 4520 = 45.20%).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct HumidityBp(pub u16);

/// Instantaneous readings collected before a control tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SensorReading {
    pub room_temp: TempMilliC,
    pub humidity: Option<HumidityBp>,
    pub sample_age_s: u32,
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

/// Desired relay transition after applying deadband and minimum-on/off guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayCommand {
    Hold,
    EnergizeHeat,
    DeEnergizeHeat,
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

/// Output produced by `ControlEngine::step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlDecision {
    pub next_state: PersistedState,
    pub relay_cmd: RelayCommand,
    pub sync: SyncPolicy,
    pub sleep_for_s: u32,
    pub redraw_display: bool,
}

/// Compact bucketed learning state (e.g. 24 hourly or 96 15-min slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningBucket {
    /// Exponentially weighted heat-demand score (0..1000).
    pub demand_permille: u16,
    /// Observed recovery rate in milli-C per minute.
    pub recovery_mc_per_min: i16,
    pub samples: u16,
}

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

/// Optional UTC wall-clock time (None before first sync or after RTC loss).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnixEpochS(pub u64);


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
                if next_state.relay == RelayState::Closed
                    && since_relay_change_s >= self.config.min_off_s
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


/* TESTS */
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_elapsed_saturates_on_skew() {
        let t0 = MonotonicS(500);
        let t1 = MonotonicS(560);
        assert_eq!(t1.elapsed_since(t0), 60);
        assert_eq!(t0.elapsed_since(t1), 0);
        assert_eq!(t0.checked_add_s(120), MonotonicS(620));
    }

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
            sample_age_s: 0,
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
    fn monotonic_helpers_saturate_and_order() {
        let t0 = MonotonicS(500);
        let t1 = MonotonicS(560);

        assert_eq!(t1.elapsed_since(t0), 60);
        assert_eq!(t0.elapsed_since(t1), 0);
        assert_eq!(t0.checked_add_s(120), MonotonicS(620));
        assert!(t1 > t0);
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
}

