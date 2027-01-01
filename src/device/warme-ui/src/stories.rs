use warme_core::display::{DisplayModeBadge, DisplayModel};
use warme_core::state::PowerBand;
use warme_core::units::{HumidityBp, TempMilliC, UnixEpochS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiStory {
    pub id: &'static str,
    pub label: &'static str,
    pub model: DisplayModel,
}

pub const STORIES: &[UiStory] = &[
    UiStory {
        id: "heat_idle",
        label: "Heat Idle",
        model: DisplayModel {
            mode: DisplayModeBadge::Heat,
            room_temp: TempMilliC(21_250),
            target_temp: Some(TempMilliC(21_000)),
            humidity: Some(HumidityBp(4_500)),
            heating_active: false,
            override_active: false,
            override_expires_utc: None,
            power_band: PowerBand::Healthy,
            low_battery_warning: false,
            sync_pending: false,
            sensor_stale: false,
            night_invert: false,
        },
    },
    UiStory {
        id: "heating_active",
        label: "Heating Active",
        model: DisplayModel {
            mode: DisplayModeBadge::Heat,
            room_temp: TempMilliC(19_750),
            target_temp: Some(TempMilliC(21_500)),
            humidity: Some(HumidityBp(3_800)),
            heating_active: true,
            override_active: false,
            override_expires_utc: None,
            power_band: PowerBand::Healthy,
            low_battery_warning: false,
            sync_pending: true,
            sensor_stale: false,
            night_invert: false,
        },
    },
    UiStory {
        id: "override_night_invert",
        label: "Override (Night)",
        model: DisplayModel {
            mode: DisplayModeBadge::Override,
            room_temp: TempMilliC(20_500),
            target_temp: Some(TempMilliC(22_500)),
            humidity: Some(HumidityBp(4_100)),
            heating_active: true,
            override_active: true,
            override_expires_utc: Some(UnixEpochS(1_700_003_600)),
            power_band: PowerBand::Reserve,
            low_battery_warning: true,
            sync_pending: true,
            sensor_stale: false,
            night_invert: true,
        },
    },
    UiStory {
        id: "off_stale_critical",
        label: "Off / Stale / Crit",
        model: DisplayModel {
            mode: DisplayModeBadge::Off,
            room_temp: TempMilliC(17_000),
            target_temp: None,
            humidity: None,
            heating_active: false,
            override_active: false,
            override_expires_utc: None,
            power_band: PowerBand::Critical,
            low_battery_warning: true,
            sync_pending: false,
            sensor_stale: true,
            night_invert: false,
        },
    },
];