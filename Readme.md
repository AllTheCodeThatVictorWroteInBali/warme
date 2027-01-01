### Wärme Smart Thermostat

The Source Code for the Wärme Smart Thermostat.

![product image](docs/assets/images/16686419-4631-4e8b-a1e6-c92f502a7f01.webp)

## Start the App

```
cargo run -p warme-fw

```

## Launch the Server

```
export STRIPE_SECRET_KEY=sk_test_your_actual_key
go run .
```

### Run All the Tests

```
cargo test -p warme-core --lib
cargo check -p warme-core --no-default-features
UPDATE_GOLDENS=1 cargo test -p warme-ui --features png-snapshots
UPDATE_GOLDENS=1 cargo test -p warme-ui --features "png-snapshots baked-font" --test storybook_snapshot
cargo test -p warme-ui --features "png-snapshots baked-font" --test storybook_snapshot
```

## Core BOM (Functional Blocks)

![warme breadboard](docs/assets/images/9b767805-9625-4819-aa8d-cafda698fbf6.webp)

| Subsystem                    | Role in Warme                                                                            | Representative Part Classes                                                                                                                                                                                                    | Notes / Watchouts                                                                                                                                                                                                  |
| :--------------------------- | :--------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **MCU & RF**                 | Runs `warme-core` + `warme-fw`, RTC wake, Wi-Fi/BLE sync                                 | ESP32-C3 module (e.g., `ESP32-C3-MINI-1` / `WROOM-02-C3`) or QFN + chip antenna                                                                                                                                                | Keep RTC GPIO wake assignments (`GPIO0–GPIO5`) clear of strapping pins (`GPIO2`, `GPIO8`, `GPIO9`); budget ~13 GPIOs total with 6-pin e-ink SPI + `DC`/`RST`/`BUSY`.                                               |
| **C-Wire Power Path**        | Always-on 24 VAC input when C-wire is present                                            | Bridge rectifier, TVS clamp, step-down buck (`3.3 V` rail), sense divider                                                                                                                                                      | Detect C-wire presence before enabling continuous polling/OTA.                                                                                                                                                     |
| **Harvesting & LFP Storage** | Millivolt/thermo-assisted energy buffering & brownout ride-through                       | Low-quiescent boost/harvester IC + `3.2 V` LiFePO4 (LFP) cell (plus `47–100 µF` low-ESR bulk reservoir / optional supercap) + buck-boost `3.3 V` regulator                                                                     | Nominal `3.2 V` sits near ESP32-C3 brownout on Wi-Fi TX and e-ink charge-pump spikes—add NTC cold-charge inhibit, keep deep-sleep `I_Q` low for `PowerBand::Critical`, and serialize Relay → E-Ink → Wi-Fi pulses. |
| **Fuel Gauge / Sense**       | Feeds `PowerState` (`vbat_mv`, `band`, `pilot_harvesting`)                               | Precision ADC divider (`ADC1`) or I2C battery monitor + comparator                                                                                                                                                             | LFP has a flat discharge curve—size divider/gauge for accurate `PowerBand` thresholds (parameterized separately from bench `3.7 V` Li-ion) and keep divider leakage negligible.                                    |
| **Latching Relay Stage**     | 2-wire millivolt dry-contact switching                                                   | Dual-coil or H-bridge-driven latching relay + flyback/snubber diodes                                                                                                                                                           | Short pulse drive only; isolate coil supply from logic ground bounce.                                                                                                                                              |
| **Temp / Humidity**          | Feeds `SensorReading` (`room_temp`, `humidity`)                                          | Digital I2C sensor (low-power RH/T, e.g., `SHT3x`/`SHT4x`)                                                                                                                                                                     | Isolate thermally from MCU, buck IC, and enclosure backplate.                                                                                                                                                      |
| **Display**                  | Renders `DisplayModel` (`416×240`) with `night_invert` & ~0.2–0.3 s fast partial refresh | Good Display `GDEY037T03` (3.7" `416×240` monochrome UC8253, 24-pin 0.5 mm FPC) + external charge-pump booster (`47–68 µH` inductor, `Si1304BDL`/`AO3400` MOSFET, `3× MBR0530` Schottkys, `25 V+` X7R MLCCs, `3–4.7 Ω` `RESE`) | Use `DESPI-C02` breakout for breadboard bring-up; gate panel `VCC` with a P-MOSFET load switch in `PowerBand::Critical`; run fast partial LUT during button bursts and a full refresh ~2–3 s after burst settle.   |
| **Controls & Debug**         | `WakeReason::Button`, flashing, bench bring-up                                           | Tactile dome/SMT buttons + RC debounce, native USB `D+/D-` (`GPIO18`/`GPIO19`) + UART header (bench/service USB-C with `5.1k` `CC1`/`CC2` pulldowns)                                                                           | Route buttons to RTC-capable GPIOs with proper pull-ups; keep USB-C for bench/internal service only and isolate `VBUS` so it never back-feeds the LFP cell or HVAC leads.                                          |
| **Passives & Protection**    | Filtering, ESD, reverse/over-voltage defense                                             | MLCC decoupling, Schottky OR-ing diodes, PTC/fuse, MOV/TVS, LFP PCM/UVLO                                                                                                                                                       | Size creepage/clearance conservatively even on low-voltage HVAC leads.                                                                                                                                             |

### warme-core

warme-core is a no_std, deterministic control kernel for a self-powered 2-wire millivolt thermostat. It takes one wake snapshot (TickInput), applies state-expiration, staleness, hysteresis, and power-band rules, and returns a ControlDecision containing the next persisted state, relay command, sync policy, display redraw flag, and deep-sleep duration.

## Architecture & Data Flow

warme-core stays decoupled from ESP32-C3 peripherals, RTOS/HAL drivers, radios, and flash/RTC writes so the control rules can be verified on the host with

```
cargo test -p warme-core
```

| Layer               | Key Types                                                | Role                                                                                                                             |
| ------------------- | -------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| **Time domains**    | `MonotonicS`, `UnixEpochS`                               | Separates boot-relative elapsed intervals (e.g., sensor age) from optional UTC wall-clock timestamps (e.g., override deadlines). |
| **Inputs**          | `TickInput`, `SensorReading`, `PowerState`, `WakeReason` | Bundles room temperature/humidity, capture time, battery/harvester telemetry, and current wall-clock/monotonic readings.         |
| **Persisted state** | `PersistedState`                                         | Compact snapshot for RTC/NVS with a single wall-clock change timestamp (`last_change_utc`) and `sync_dirty` flag.                |
| **Engine**          | `ControlEngine`, `ControlConfig`                         | Holds thresholds (`deadband_mc`, `min_on_s`, `min_off_s`, `max_sensor_age_s`, sleep intervals) and runs `step`.                  |
| **Outputs**         | `ControlDecision`, `RelayCommand`, `SyncPolicy`          | Tells the firmware what to do on the relay, radio, display, and sleep timer without performing I/O.                              |

## How `ControlEngine::step` Executes

1. **Override expiration:** When `override_setpoint`, `override_expires_utc`, and `now_utc` are all present and `now_utc >= override_expires_utc`, clears the override, marks `sync_dirty = true`, and requests a display redraw. If `now_utc` is `None`, the override remains intact until time recovers.
2. **Stale-sensor guard:** Computes `now_mono.elapsed_since(sensors.captured_at)`. If it exceeds `max_sensor_age_s`, returns `RelayCommand::Hold`, preserves `next_state.relay`, applies the band's sync policy, and clamps `sleep_for_s` to `stale_retry_sleep_s`.
3. **Relay & hysteresis gating:** Resolves `effective_target` (`override_setpoint` or `base_setpoint`) and computes elapsed time since `last_change_utc` using saturating subtraction when both UTC values exist (falling back to `0` if missing).
   - In `ThermostatMode::Off`, de-energizes a `Closed` relay once the guard clears.
   - In `Heat` or `Override`, uses `target_mc ± deadband_mc` plus `min_off_s` (before closing) and `min_on_s` (before opening) to prevent short-cycling.
   - On any relay transition, updates `relay`, stamps `last_change_utc` if `now_utc` is `Some`, sets `sync_dirty = true`, and sets `redraw_display = true`.
4. **Power-band policy:** Maps `PowerBand` (`Healthy`, `Reserve`, `Critical`) to `sleep_for_s` and gates `SyncPolicy` (`Skip` under `Critical`, `Opportunistic` when `sync_dirty` in `Healthy`/`Reserve`).

## Trade-Offs & Remaining Edge Cases

Single wall-clock guard: Using last_change_utc for relay timing simplifies persistence, but clock jumps or missing UTC can distort min_on_s / min_off_s behavior compared to a dedicated monotonic relay guard.

Stale-while-heating hold: Holding RelayState::Closed during stale readings protects against chattering, but an extended sensor outage would leave heat on unless paired with a hardware/firmware safety cap.

Guard symmetry: The Off-mode shutoff check currently mirrors min_off_s rather than a dedicated shutoff/minimum-on rule, and DisplayModel / LearningBucket are defined as domain types ahead of rendering and scheduling logic.

## Todo/ Roadmap

#### Phase 1: Hardware-Free (warme-core + Host Tests)

Everything here compiles and passes with:

```
cargo test -p warme-core
```

No dev kit, sensor, or relay required.

- ✅ **Button & input reducer**: Define ButtonEvent (e.g., ModeCycle, SetpointUp, SetpointDown, ClearOverride) and a pure PersistedState::apply_button(...) reducer that updates mode / base_setpoint / override_setpoint / override_expires_utc, sets sync_dirty, and returns redraw_display.

- ✅ Mocked button test suite: Unit tests for mode cycling, setpoint clamping, manual override activation/clearing, and coalescing rapid presses before persisting.

- ✅ Lost-UTC & clock-jump edge tests: Tests covering now_utc == None during overrides, backward/forward wall-clock jumps on last_change_utc, and whether you want a monotonic fallback cap.

- ✅ **Guard symmetry check**: Decide and test ThermostatMode::Off shutoff timing (using min_on_s vs. min_off_s when closing a heated relay).

- ✅ **Display view-model builder**: Pure DisplayModel::from_state(&PersistedState, &SensorReading, &PowerState) helper so golden-image or snapshot tests can verify UI state without a screen.

- ✅ **Persistence framing traits**: Define no_std snapshot encode/decode boundaries (versioned struct layout + checksum) in warme-core so warme-fw only handles RTC/NVS I/O.

#### Phase 2: Hardware-Wired (warme-fw on ESP32-C3)

Break each subsystem into wire → read/drive → verify across deep sleep so you only touch one physical risk at a time.

- Buttons & Wake Path
  Wire: Connect tactile buttons to RTC-capable GPIOs with proper pull-ups/pull-downs and hardware/RC debounce as needed.

- **In-RAM burst coalescing (warme-fw)**: Wake on button, apply each debounced ButtonEvent to an in-memory PersistedState copy so the user sees immediate setpoint movement, hold a short settle window (e.g., 250–500 ms after the last press), then do one NVS write and one sync-dirty evaluation for the whole burst.

- Firmware: Map WakeReason::Button + debounced GPIO reads into ButtonEvent, coalesce bursts into one PersistedState snapshot, and log diffs across deep sleep.

- Display (Memory / E-Ink)
  Wire: Connect SPI/control lines (plus power-gating if used).

- Firmware: Drive DisplayModel redraws only when decision.redraw_display is true, honoring night_invert and PowerBand.

- Temperature / Humidity Sensor
  Wire: Connect sensor bus (I2C/SPI, pull-ups, decoupling).

- Firmware: Populate SensorReading with real captured_at monotonic timestamps, then run the stale-sensor and jitter tests you held off on.

- 2-Wire Millivolt Latching Relay
  Wire: Connect coil driver stage and 2-wire millivolt leads (isolated from logic rails).

- Firmware: Execute RelayCommand::EnergizeHeat / DeEnergizeHeat as short pulses, verify RelayState tracking after brownouts, and confirm a firmware/hardware max-burn safety cap if needed.

- Power Harvester & Radio Sync
  Wire: Connect VBAT / thermopile harvester sensing and antenna path.

- Firmware: Feed PowerState (vbat_mv, band, pilot_harvesting), enforce SyncPolicy (Skip / Opportunistic / Immediate), and validate UTC sync recovery against override_expires_utc.

## Phase 3: Hardware, Software & Manufacturing Docs

- **PCB & power architecture:** Custom ESP32-C3 board supporting both 2-wire millivolt (harvesting/deep-sleep) and C-wire (always-on) power paths, isolated latching relay drive, reverse-polarity/transient protection, ERC/DRC sign-off, Gerbers, BOM, and pick-and-place outputs.
- **Firmware variants:**
  - Millivolt/harvested profile (duty-cycled, RTC/NVS snapshots, strict `PowerBand` gating).
  - C-wire "always-on" profile (continuous telemetry, faster polling, OTA readiness).
- **Enclosure & mechanical CAD:** Finalized 3D model, tolerances, draft angles, cutout drawings, DFMA review, and case fabrication documents (CNC/injection-mold drawings, surface finish specs, material callouts).
- **Backend & cloud:** App server (auth, device provisioning, telemetry ingestion, OTA, webhook/alerting), database schema, rate limits, staging/prod environments.
- **Client surfaces:**
  - Mobile app (BLE/Wi-Fi onboarding, schedules, overrides, push alerts).
  - Web app & marketing site (landing pages, docs, SEO, analytics).
  - Customer dashboard (multi-device control, usage history, billing/support).
  - Admin dashboard (fleet health, firmware rollouts, support diagnostics, RMA tracking).
- **Manufacturing test jig & factory flashing:** Pogo-pin test fixture, calibration/burn-in script, MAC/serial provisioning, fuse/secure-boot locking.
- **Security & privacy baseline:** TLS pinning/cert rotation, encrypted local storage, token revocation, data retention policy.
- **QA & HIL testing:** Hardware-in-the-loop rig simulating millivolt/C-wire loads, brownouts, sensor faults, and clock loss.

## Phase 4: Entity, Compliance & Go-To-Market

- **Legal & operations:** LLC formation, EIN, business banking, IP/trademark checks, terms of service, privacy policy, product liability insurance.
- **Regulatory & safety certifications:** FCC/CE/IC RF & EMC pre-scans and lab testing; UL/CSA safety evaluations where applicable to HVAC/line-adjacent hardware; RoHS/REACH documentation.
- **Supply & fulfillment setup:** Supplier MSAs, MOQ/payment terms, customs/HS codes, 3PL/warehouse onboarding, RMA/warranty workflow.
- **GTM & channels:** Direct-to-consumer launch, Amazon FBA prep (UPC/EAN, packaging compliance, listing assets), contractor/installer outreach, launch pricing and support playbooks.
- **Packaging & inserts:** Retail box dielines, QR quick-start guide, wiring warnings (2-wire millivolt vs. C-wire identification), tamper/serial labels.
- **Support & docs:** Install guides, HVAC compatibility checker, troubleshooting matrix, CS escalation runbook.

## Phase 5: First Production Run (Pilot / EVT–PVT to MP)

- **Pre-run:** Golden samples approved, component kitting verified, tooling T1/first-article inspection (FAI) passed, escrow/deposit cleared.
- **Execution:** Pilot build (e.g., 100–500 units), AOI/X-ray/functional test pass-rate tracking, firmware flashing + serial binding.
- **Release & feedback:** Quarantine/rework loop for defects, field pilot install cohort, final BOM cost reconciliation, and go/no-go gate for full mass production.
- **Traceability & recall readiness:** Lot-to-serial mapping, component batch logs, incoming QC acceptance criteria.
