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
