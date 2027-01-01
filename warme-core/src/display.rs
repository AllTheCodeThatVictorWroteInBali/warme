use crate::engine::{PowerState, SensorReading};
use crate::state::{PersistedState, PowerBand, RelayState, ThermostatMode};
use crate::units::{HumidityBp, TempMilliC, UnixEpochS};
use crate::time::MonotonicS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayModeBadge {
    Off,
    Heat,
    Override,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayModel {
    pub mode: DisplayModeBadge,
    pub room_temp: TempMilliC,
    pub target_temp: Option<TempMilliC>,
    pub humidity: Option<HumidityBp>,
    pub heating_active: bool,
    pub override_active: bool,
    pub override_expires_utc: Option<UnixEpochS>,
    pub power_band: PowerBand,
    pub low_battery_warning: bool,
    pub sync_pending: bool,
    pub sensor_stale: bool,
    pub night_invert: bool,
}

impl DisplayModel {
    pub fn from_state(
        state: &PersistedState,
        sensors: &SensorReading,
        power: &PowerState,
        now_mono: MonotonicS,
        max_sensor_age_s: u64,
    ) -> Self {
        let override_active =
            state.mode == ThermostatMode::Override && state.override_setpoint.is_some();

        let target_temp = match state.mode {
            ThermostatMode::Off => None,
            ThermostatMode::Override => state.override_setpoint.or(Some(state.base_setpoint)),
            ThermostatMode::Heat => Some(state.base_setpoint),
        };

        let mode_badge = match state.mode {
            ThermostatMode::Off => DisplayModeBadge::Off,
            ThermostatMode::Heat => DisplayModeBadge::Heat,
            ThermostatMode::Override => DisplayModeBadge::Override,
        };

        Self {
            mode: mode_badge,
            room_temp: sensors.room_temp,
            target_temp,
            humidity: sensors.humidity,
            heating_active: matches!(state.relay, RelayState::Closed),
            override_active,
            override_expires_utc: if override_active {
                state.override_expires_utc
            } else {
                None
            },
            power_band: power.band,
            low_battery_warning: matches!(power.band, PowerBand::Reserve | PowerBand::Critical),
            sync_pending: state.sync_dirty,
            sensor_stale: now_mono.0.saturating_sub(sensors.captured_at.0) > max_sensor_age_s,
            night_invert: state.night_invert,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SyncPolicy;
    use crate::time::MonotonicS;

    fn sample_state() -> PersistedState {
        PersistedState {
            mode: ThermostatMode::Heat,
            base_setpoint: TempMilliC(21_000),
            override_setpoint: None,
            override_expires_utc: None,
            relay: RelayState::Open,
            last_change_utc: Some(UnixEpochS(1_700_000_000)),
            night_invert: false,
            sync_dirty: false,
        }
    }

    fn sample_sensors() -> SensorReading {
        SensorReading {
            room_temp: TempMilliC(20_250),
            humidity: Some(HumidityBp(4_200)),
            captured_at: MonotonicS(100),
        }
    }

    fn sample_power(band: PowerBand) -> PowerState {
        PowerState {
            vbat_mv: 3_900,
            band,
            pilot_harvesting: true,
            estimated_reserve_j: 4_000,
            sampled_at: MonotonicS(100),
        }
    }

    #[test]
    fn off_mode_hides_target_and_clears_override_badge() {
        let mut state = sample_state();
        state.mode = ThermostatMode::Off;
        state.override_setpoint = Some(TempMilliC(23_000));
        state.override_expires_utc = Some(UnixEpochS(1_700_003_600));

        let view = DisplayModel::from_state(
            &state,
            &sample_sensors(),
            &sample_power(PowerBand::Healthy),
            MonotonicS(100),
             300,
        );

        assert_eq!(view.mode, DisplayModeBadge::Off);
        assert_eq!(view.target_temp, None);
        assert!(!view.override_active);
        assert_eq!(view.override_expires_utc, None);
    }

    #[test]
    fn override_projects_target_expiry_and_night_invert() {
        let mut state = sample_state();
        state.mode = ThermostatMode::Override;
        state.override_setpoint = Some(TempMilliC(22_500));
        state.override_expires_utc = Some(UnixEpochS(1_700_003_600));
        state.night_invert = true;
        state.sync_dirty = true;

        let view = DisplayModel::from_state(
            &state,
            &sample_sensors(),
            &sample_power(PowerBand::Reserve),
            MonotonicS(100),
            300,
        );

        assert_eq!(view.mode, DisplayModeBadge::Override);
        assert_eq!(view.target_temp, Some(TempMilliC(22_500)));
        assert!(view.override_active);
        assert_eq!(view.override_expires_utc, Some(UnixEpochS(1_700_003_600)));
        assert!(view.low_battery_warning);
        assert!(view.sync_pending);
        assert!(view.night_invert);
        let _ = SyncPolicy::Opportunistic;
    }

    #[test]
    fn stale_sensor_flags_display_model() {
        let state = sample_state();
        let mut sensors = sample_sensors();
        sensors.captured_at = MonotonicS(0);

        let view = DisplayModel::from_state(
            &state,
            &sensors,
            &sample_power(PowerBand::Healthy),
            MonotonicS(600),
            300,
        );

        assert!(view.sensor_stale);
    }
}