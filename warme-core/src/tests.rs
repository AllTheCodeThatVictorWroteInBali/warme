
use crate::state::*;
use crate::time::*;
use crate::units::*;
use crate::engine::*;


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
