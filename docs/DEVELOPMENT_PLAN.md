# titan-lcd Development Plan

**Status:** active roadmap  
**Baseline:** `v0.0.1`  
**Last updated:** 2026-12-04

This document turns the current fullscreen sensor dashboard into a configurable
LCD widget application. It is organized as small, independently verifiable
milestones so development can advance one useful increment at a time without
destabilizing the working dashboard.

The phase numbers are planning identifiers, not deadlines. A phase is complete
only when its exit criteria are met. Branching, development builds and public
release automation are defined in [RELEASE_PROCESS.md](RELEASE_PROCESS.md).

## 1. Product goals

By `v1.0.0`, titan-lcd should provide:

- A fullscreen LCD dashboard divided into three equal configurable slots.
- Digital and analog clocks, one- or two-sensor temperature widgets, local
  images and animated GIFs, weather, and cryptocurrency quotes.
- Named compositions such as `overview`, `thermals` and `clock`, including
  system load and memory readings from `/proc`.
- A desktop settings window with preview, appearance controls, validation and
  live reload of the running dashboard.
- Optional autostart and a desktop indicator with **Open settings**, **Reload**
  and **Quit** actions.
- A minimal GNOME Shell extension for the top bar, plus StatusNotifierItem
  support for other desktops.
- Verified support for Ubuntu/GNOME, Omarchy/Hyprland and KDE Plasma Wayland.
- Tagged GitHub Releases, Debian/Ubuntu installation through APT and Arch
  installation through AUR.
- Recovery from display hotplug, suspend/resume and temporary provider or
  network failures.

### Non-goals for v1.0.0

- Fan, pump or RGB control through the iCUE LINK USB hub.
- Arbitrary third-party native plugins or an untrusted plugin sandbox.
- Windows or macOS support.
- Requiring a DRM lease: fullscreen remains the supported default. Lease mode
  is experimental and compositor-dependent.
- Requiring a paid market-data account. Cryptocurrency quotes cover the initial
  quote-widget requirement; stock providers are an extension point.

## 2. Working agreements

1. **Small vertical slices.** Prefer a schema change, provider, UI and tests
   for one widget over a large horizontal rewrite.
2. **Keep the dashboard usable.** The existing `overview` behavior must remain
   available as the default composition while the new engine is introduced.
3. **One phase at a time.** Do not start optional work from a later phase unless
   it unblocks the current milestone.
4. **Tests before hardware.** Parser, configuration and provider behavior is
   verified with fixtures before testing on the physical LCD.
5. **Fail closed on display setup.** Never change desktop outputs without an
   explicit apply action, and never apply an incomplete or ambiguous layout.
6. **No blocking work on the UI thread.** Sensor, image, GIF and network work
   stays in provider or worker threads.
7. **No secrets in Git or logs.** API keys come from environment variables or a
   desktop secret store and are redacted from diagnostics.
8. **Documentation is part of the increment.** Update configuration examples,
   CLI help and user documentation when behavior changes.
9. **Release only validated artifacts.** Every release passes automated checks
   and the hardware checks relevant to its changes.
10. **Follow the branch workflow.** Ticket branches target `develop`; only a
    completed phase is merged into `main`. Development and stable packages are
    built by GitHub Actions as described in
    [RELEASE_PROCESS.md](RELEASE_PROCESS.md).

### Suggested development session

A typical session should produce one reviewable increment:

1. Select a single unchecked item from the active phase.
2. Add or update fixtures and unit tests.
3. Implement the smallest working change.
4. Run `cargo fmt --check`,
   `cargo clippy --all-targets --all-features -- -D warnings`,
   `cargo test --all-features` and `cargo build --release`.
5. Run the affected CLI or hardware check.
6. Review the full diff and update documentation.
7. Record the validation results and leave a reviewable change.

There is no requirement to finish a whole phase in one day. An incomplete item
must leave `develop` compiling and the existing dashboard functional.

## 3. Target architecture

### Processes and responsibilities

- **Dashboard process:** owns the Slint LCD window, fullscreen placement,
  provider lifecycle and widget state.
- **Settings process:** opened with `titan-lcd settings`; edits a validated
  configuration and asks the running dashboard to reload it.
- **GNOME Shell extension:** displays a top-panel icon when the dashboard is
  available and invokes its settings action.
- **StatusNotifierItem:** exposes equivalent Open settings, Reload and Quit
  actions on KDE, Hyprland/Omarchy, and GNOME when AppIndicator support is
  used as a fallback.
- **Session D-Bus service:** owns the application instance name and provides
  status, OpenSettings, Reload and Quit operations. The GNOME extension uses
  this interface; a direct CLI launch remains a fallback.

### Dashboard data flow

The current provider model remains the basis:

```text
widget configuration
        |
        v
provider registry ----> worker threads ----> typed application events
                                                  |
                                                  v
                                      Slint event-loop dispatcher
                                                  |
                                                  v
                                      slot/widget models (UI thread)
```

Required changes from the current implementation:

- Route events by stable widget ID, not by the position of a metric in a list.
- Replace fixed clock/metric events with typed widget events or a common event
  envelope with typed payloads.
- Let providers be constructed from configured widgets instead of starting a
  fixed set of threads.
- Restart providers cleanly after configuration reload while keeping the UI
  window alive.
- Update Slint models only through the UI event loop.
- Treat an empty or failed slot independently; one failed provider must not
  prevent the other two widgets from rendering.

Likely module boundaries, to be introduced only when needed:

```text
src/widgets/          widget definitions, state and registry
src/providers/        local and remote data providers
src/settings.rs       settings-process coordination
src/ipc.rs            session D-Bus interface
src/autostart.rs      XDG Autostart and systemd-user integration
src/output/layout.rs  compositor-neutral layout types
src/output/gnome.rs   gdctl backend
src/output/hyprland.rs
src/output/kde.rs
ui/widgets/           reusable Slint widget components
ui/settings.slint     desktop settings window
extensions/gnome/     GNOME Shell extension
packaging/            distribution metadata
```

### Three-slot layout

- Slot indices are `0`, `1` and `2`, ordered from top to bottom in portrait
  mode and in the equivalent visual order after rotation.
- Each slot receives one third of the available content height. Integer
  rounding and any remainder pixels must be deterministic and covered by
  tests at both `720x1280` and `1280x720`.
- A slot contains exactly one configured widget or an explicit empty widget.
- All widgets share common appearance options where meaningful: title
  visibility, foreground/background colors, font scale and padding.
- Widget-specific options live below that widget's configuration and are
  validated by its own schema.

## 4. Configuration direction

The final field names may change during implementation, but the schema should
move from a flat metric list toward versioned widget compositions such as:

```toml
config_version = 1

[display]
connector = "DP-3"
mode = "fullscreen"
rotation = 0

[appearance]
theme = "dark"
font_scale = 1.0

[autostart]
enabled = false
method = "auto" # auto | xdg | systemd

[[widgets]]
slot = 0
kind = "digital_clock"
options = { format = "24h", show_seconds = true, show_date = true }

[[widgets]]
slot = 1
kind = "temperature"

# Illustrative only: one or two sensor selectors are accepted.
[[widgets.sensors]]
kind = "hwmon"
chip = "coretemp"
label = "Package id 0"
title = "CPU"

[[widgets.sensors]]
kind = "nvidia"
title = "GPU"

[[widgets]]
slot = 2
kind = "weather"
options = { location_name = "Madrid", latitude = 40.4168, longitude = -3.7038, units = "metric" }
```

Configuration requirements:

- Add `config_version` before introducing the widget schema.
- Validate duplicate slots, unknown widget kinds, missing required options,
  invalid colors, unsafe paths and sensor counts outside the supported range.
- Migrate the current `metrics` configuration to an equivalent default
  composition, or reject it with a precise migration message. Silent data loss
  is not acceptable.
- Save through a temporary file, flush it and atomically rename it. Preserve a
  last-known-good backup when replacing an existing configuration.
- Do not store raw API keys in examples, fixtures or commits.

## 5. Milestone overview

| Phase | Target version | Milestone | Main outcome |
|---|---|---|---|
| 0–1 | `v0.0.1` | Current baseline | CLI, providers, fullscreen dashboard and GNOME setup |
| 2 | `v0.1.0` | Widget engine | Three equal slots, versioned configuration, registry and CI |
| 3 | `v0.2.0` | Local widgets | Digital/analog clocks, dual temperatures, image and GIF |
| 4 | `v0.3.0` | Remote widgets | Weather and cryptocurrency integrations with offline behavior |
| 5 | `v0.4.0` | Settings and autostart | Desktop editor, live reload and configurable startup |
| 6 | `v0.5.0` | Desktop indicator | GNOME extension and StatusNotifierItem |
| 7 | `v0.6.0` | Multi-desktop support | Shared backend API plus Hyprland/Omarchy and KDE backends |
| 8 | `v0.7.0` | Runtime resilience | Hotplug, suspend, provider recovery and experimental lease |
| 9 | `v0.8.0` → `v1.0.0` | Distribution | Expanded release artifacts and package validation; APT/AUR at v1.0.0 |

Every ticket merged into `develop` produces a draft development prerelease.
When a phase passes its exit gate, the phase PR from `develop` into `main`
produces a public `.deb` release after `production` approval. No local release
build or manual version tag is required. See
[RELEASE_PROCESS.md](RELEASE_PROCESS.md) for the complete workflow.

## 6. Detailed phases

### Phase 2 — Widget engine and three-slot layout (`v0.1.0`)

**Goal:** replace the fixed overview layout with a configurable engine while
preserving the current clock and sensor behavior.

**Increments:**

1. Add a versioned configuration schema, three-slot validation and migration
   tests for the current `metrics` format.
2. Introduce widget IDs, typed state/events and a provider registry. Keep the
   existing mpsc-to-Slint threading model.
3. Split the Slint dashboard into reusable slot and widget components. Render
   exactly three equal regions in both orientations.
4. Migrate the digital clock and a single-sensor temperature card to the new
   engine. Make `overview` an alias for the default three-slot composition.
5. Add GitHub Actions for formatting, clippy, tests and a release build with
   the pinned Rust toolchain from [RELEASE_PROCESS.md](RELEASE_PROCESS.md),
   with required PR checks on `develop` and `main`.
6. Implement the branch-based release pipeline from
   [RELEASE_PROCESS.md](RELEASE_PROCESS.md): draft development prereleases on
   every merge into `develop` and a public `.deb` after the phase PR into
   `main` and `production` approval.

**Verification:** configuration/migration tests, deterministic layout tests,
provider restart test and a physical LCD run using the default composition.

**Exit gate:** the current dashboard can be reproduced through widget
configuration, each slot can independently show a clock or temperature, and no
regression appears in fullscreen placement.

### Phase 3 — Local widget catalog (`v0.2.0`)

**Goal:** provide all widgets that do not require network access.

**Increments:**

1. Extend the digital clock with 12/24-hour mode, optional seconds/date and
   appearance options.
2. Add an analog clock rendered with Slint primitives; verify hand angles at
   midnight, noon and representative times.
3. Extend the temperature widget to one or two selectable sensors, including
   CPU and GPU, with independent labels and clear unavailable states.
4. Add a local PNG/JPEG image widget with `contain`, `cover` and `stretch` fit
   modes and path validation.
5. Add animated GIF support. Decode outside the UI thread, honor frame delays,
   cap decoded dimensions/frame memory and avoid unbounded frame buffering.
6. Measure rendering cost on the Titan and reduce update frequency or frame
   size when necessary.
7. Add a system load/memory widget using the existing `/proc` provider and
   named `overview`, `thermals` and `clock` compositions on top of the slot
   engine.

**Verification:** unit tests for sensor selection and time calculations, image
fixtures, malformed/truncated GIF tests and visual checks in every slot and
rotation.

**Exit gate:** every local widget can be assigned to any slot, two temperatures
render simultaneously, and GIF playback does not stall clock or sensor updates.

### Phase 4 — Weather and market integrations (`v0.3.0`)

**Goal:** add remote data without making the dashboard dependent on network
availability.

**Increments:**

1. Build a shared remote-provider layer with HTTPS, connection/read timeouts,
   bounded response sizes, per-provider refresh intervals, exponential backoff
   with jitter and cancellation on shutdown.
2. Add weather through Open-Meteo geocoding/forecast APIs. Store a display name
   and coordinates, support metric/imperial units and show condition,
   temperature and last-update age.
3. Add a quote widget model and a CoinGecko cryptocurrency provider with asset
   ID, quote currency and optional change percentage.
4. Define the stock-provider interface. Add a concrete stock source only after
   its terms, rate limits and credential handling are documented.
5. Cache the last valid reading in memory and show an explicit stale/offline
   state instead of presenting old data as current.
6. Test HTTP fixtures, malformed JSON, rate limiting, timeouts and recovery
   without making real network requests in unit tests.

**Verification:** offline start, network loss/recovery, invalid location or
asset, and a security review of HTTP and credential handling.

**Exit gate:** weather and cryptocurrency widgets work in any slot, remote
failures never freeze the UI, and no secret or sensitive request data appears
in logs.

### Phase 5 — Settings window and autostart (`v0.4.0`)

**Goal:** make all dashboard configuration editable without hand-editing TOML.

**Increments:**

1. Add `titan-lcd settings` with a desktop Slint window, a three-slot preview
   and read-only inspection of the active configuration.
2. Add widget selection and per-widget editors, sensor pickers based on
   discovered devices, appearance/theme controls, rotation and output choice.
3. Implement validation, atomic save, backup and D-Bus-triggered live reload.
   Changing widgets, theme or refresh intervals must not require a dashboard
   restart; output changes may be reapplied through the existing guardian.
4. Add autostart status/enable/disable operations to both CLI and settings UI.
   Use XDG Autostart as the common desktop mechanism and a `systemd --user`
   service where supported. `auto` chooses the available backend.
5. Ensure autostart is opt-in and starts the dashboard only after the graphical
   session and required environment are available.

**Verification:** invalid settings are rejected before saving, interrupted
writes preserve the old file, reload updates the LCD, and enable/disable
survives logout/login tests on GNOME.

**Exit gate:** a user can configure all three slots and appearance from the
settings window, see the result live, and control autostart without manually
installing service files.

### Phase 6 — GNOME extension and desktop indicator (`v0.5.0`)

**Goal:** provide quick access to settings while the dashboard is running.

**Increments:**

1. Complete the session D-Bus interface for dashboard status, OpenSettings,
   Reload and Quit, including single-instance behavior and safe timeouts.
2. Add a StatusNotifierItem with Open settings, Reload and Quit. Keep its D-Bus
   work off the Slint UI thread.
3. Add a small GNOME Shell extension under `extensions/gnome/` with a panel
   icon, running-state detection and an Open settings action. Declare only
   GNOME versions actually validated.
4. Use AppIndicator/KStatusNotifierItem support as the GNOME fallback and as
   the common integration for KDE and compatible Hyprland bars.
5. Document extension installation, upgrade, logout/login requirements and
   conflicts with other tray providers.

**Verification:** service restart, settings launch from both indicator types,
extension disable/enable and clean behavior when the dashboard exits.

**Exit gate:** the GNOME top-bar icon opens settings, the common indicator works
on KDE and Omarchy, and no indicator action can block or duplicate the
dashboard process.

### Phase 7 — Multi-desktop output support (`v0.6.0`)

**Goal:** support Ubuntu/GNOME, Omarchy/Hyprland and KDE Plasma without
weakening display-safety checks.

**Increments:**

1. Move compositor-neutral layout types out of the GNOME module and introduce
   an output-backend interface for capture, validation, plan and apply. Prove
   no GNOME behavior changes with existing fixtures.
2. Add a Hyprland backend using machine-readable `hyprctl` output and explicit
   runtime monitor changes. Detect command/configuration capabilities by
   version instead of assuming one syntax.
3. On Omarchy, do not edit distribution-managed files or overwrite monitor
   panel state. Document how runtime setup interacts with persisted Omarchy
   monitor settings.
4. Add a KDE backend using `kscreen-doctor`, preserving active outputs, modes,
   scales and positions.
5. Keep a manual/generic backend that explains how to enable the Titan when no
   safe automated backend exists.
6. Extend `doctor` with compositor, selected backend, protocol capabilities and
   actionable diagnostics.

**Verification:** parser fixtures for each compositor, dry-run output plans,
cross-checks against DRM state and physical/virtual session tests on all three
desktops.

**Exit gate:** fullscreen works on all three desktops, guided setup is available
where safely implemented, and unsupported setups fail with instructions rather
than altering the wrong monitor.

### Phase 8 — Runtime resilience and experimental lease (`v0.7.0`)

**Goal:** make long-running and autostarted operation reliable.

**Increments:**

1. Detect LCD disconnect/reconnect and recreate placement without covering the
   primary monitor. Replace startup-only retries with a bounded state machine.
2. Recover NVIDIA, sensor and remote providers after suspend/resume, driver
   errors and extended network outages.
3. Add appropriate service restart policy, shutdown handling and rate-limited
   logs for autostarted operation.
4. Profile CPU/GPU and memory usage with clocks, GIF and remote widgets active
   for an extended soak test.
5. Prototype `wp_drm_lease_v1` behind an experimental configuration flag on
   compositors that advertise it. Keep fullscreen as the default and preserve
   the working setup if leasing fails.

**Verification:** repeated hotplug, suspend/resume, offline soak, clean service
stop/start and visual confirmation after recovery.

**Exit gate:** the dashboard recovers without manual intervention in the tested
scenarios. Lease mode may remain experimental and is not a `v1.0.0` blocker.

### Phase 9 — Packaging and distribution (`v0.8.0` → `v1.0.0`)

**Goal:** provide reproducible installation for Ubuntu/Debian and Arch/Omarchy.

**Increments:**

1. Add application icon, `.desktop` file, user-service/autostart templates,
   license/readme inclusion and install paths following distro conventions.
2. Extend the existing branch-based release automation with a binary tarball,
   AppImage if maintainable and the GNOME extension ZIP, in addition to the
   `.deb` and SHA-256 checksums already produced on every public release.
3. Validate `.deb` installation, upgrade and removal on supported Ubuntu
   releases.
4. At `v1.0.0`, publish an APT repository with signed metadata and documented
   release-key installation and rotation instructions.
5. At `v1.0.0`, publish an AUR package, initially `titan-lcd-bin` from a
   checksummed release artifact; add a source-built `titan-lcd` package if it
   can be kept reproducible.
6. Test fresh install, upgrade, uninstall and autostart behavior on Ubuntu,
   Omarchy and an Arch KDE environment.
7. Publish `v0.8.0` release candidates, resolve installation and upgrade
   findings, then publish `v1.0.0` after the complete core-feature matrix
   passes.

**Verification:** clean VM/container checks where GUI sessions permit, package
linter output, checksum/signature verification and installation from the
published APT and AUR instructions.

**Exit gate:** a new user can install and run titan-lcd from GitHub Releases,
APT or AUR and can upgrade without losing a valid configuration.

## 7. Test and compatibility matrix

Automated tests run for every phase. Hardware/session validation is scoped to
the changed subsystem.

| Area | Ubuntu/GNOME | Omarchy/Hyprland | KDE Plasma Wayland |
|---|---|---|---|
| DRM detection and EDID | Required | Required | Required |
| Fullscreen on Titan | Required | Required | Required |
| Guided output setup | `gdctl` | `hyprctl`, version-aware | `kscreen-doctor` |
| Settings and live reload | Required | Required | Required |
| Autostart | XDG + systemd user | XDG or documented native integration | XDG + systemd user where present |
| Indicator | Native extension + SNI fallback | SNI-capable bar | SNI |
| Hotplug and suspend | Required before v1 | Required before v1 | Required before v1 |
| Package installation | `.deb`; APT at v1.0.0 | AUR at v1.0.0 | AUR at v1.0.0 on Arch; `.deb` on KDE Ubuntu variants |

Record tested distro, compositor and GPU driver versions in each release's
validation notes. Do not claim support for versions that have not been tested.

## 8. Security and privacy requirements

- Use HTTPS for remote providers; set strict timeouts and response-size caps.
- Keep network and image decoders out of the UI thread and handle malformed
  inputs without panicking.
- Bound GIF dimensions, frame count/memory and queued frames to limit resource
  exhaustion.
- Read API keys from environment variables or the desktop secret store. Never
  write them to fixtures, shell history examples, logs or `doctor` output.
- Invoke compositor tools with argument arrays, not a shell command assembled
  from user-controlled text.
- Restrict control IPC to the user's session and validate incoming requests.
- Treat image paths and remote locations as user data; do not transmit local
  paths to remote services.
- Sign APT repository metadata and publish checksums for GitHub artifacts.
- Review external-provider and packaging changes with a security-focused code
  review before release.

## 9. Feature traceability

| Requested feature | Delivery |
|---|---|
| Three equal configurable screen areas | Phase 2; editor in phase 5 |
| Digital clock | Migrated in phase 2; options expanded in phase 3 |
| Analog clock | Phase 3 |
| CPU/GPU and selectable sensors, one or two values | Single value in phase 2; dual value in phase 3 |
| Local image or GIF | Phase 3 |
| Weather for a chosen place through an external API | Phase 4, Open-Meteo |
| Stock or cryptocurrency price through an external API | Phase 4, CoinGecko; stock-provider extension point |
| Reusable widget/provider integrations | Registry in phase 2; remote framework in phase 4 |
| Existing `overview`/`thermals`/`clock` presets and `/proc` UI goal | Phases 2–3 |
| Settings panel and appearance customization | Phase 5 |
| Configurable system autostart | Phase 5 |
| GNOME top-bar icon that opens settings | Phase 6, native extension |
| Common desktop indicator | Phase 6, StatusNotifierItem |
| Ubuntu, Omarchy and another DE | Phases 6–7: GNOME, Hyprland/Omarchy and KDE Plasma |
| Installer in GitHub Releases | Draft development builds from phase 2; public `.deb` on every stable phase release; expanded artifacts in phase 9 |
| APT and AUR installation | `v1.0.0` in phase 9 |
| Existing hotplug/suspend robustness goal | Phase 8 |
| Existing DRM lease goal | Experimental in phase 8 |

## 10. Definition of done for a phase

A phase is complete when:

- Its listed features work with the default configuration and with invalid or
  missing optional inputs.
- Formatting, clippy, unit/integration tests and release build pass.
- New parsers and providers have fixture-based failure tests.
- The relevant physical LCD or desktop-session checks are recorded.
- README, configuration examples and CLI/help text match actual behavior.
- The full diff has been reviewed and important findings fixed.
- `AGENTS.md` and this roadmap reflect the new state.
- Every issue in the phase milestone is closed and the phase PR from `develop`
  into `main` has been reviewed.
- The maintainer approves the `production` environment, after which the stable
  tag and public release are created automatically.

## 11. Next actions

Start phase 2 with these focused tasks:

1. Establish `develop` and its protections, implement CI and the branch-based
   release pipeline (#5 and #42), and set the phase target version to `0.1.0`.
2. Design `config_version = 1` and the three-slot TOML schema with migration
   tests for the current `metrics` configuration.
3. Introduce widget IDs and event routing without changing the rendered
   dashboard yet.
4. Implement the equal-three-slot Slint layout and migrate the digital clock.
5. Migrate a single-sensor temperature widget and preserve `overview` as the
   default composition.
6. Validate the result on the physical Titan, close the milestone and open the
   phase PR into `main`; production approval creates `v0.1.0` automatically.
