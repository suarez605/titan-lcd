# titan-lcd

Widget panel for the **Corsair iCUE LINK Titan II RX LCD** (5", 720x1280,
DisplayPort) on Linux. Shows a clock, date and live sensor readings
(CPU/GPU/NVMe temperature, system load) fullscreen on the small LCD screen
while leaving the rest of your desktop untouched.

Written in Rust with a [Slint](https://slint.dev) UI. Works on
GNOME/Wayland (Mutter), using `gdctl` to enable the LCD as a logical monitor.

> **Status:** phase 1 (dashboard + guided output setup). DRM lease mode,
> extra presets and packaging are planned. See the
> [development plan](docs/DEVELOPMENT_PLAN.md) for the full roadmap.

## Requirements

- Linux with a GNOME/Mutter Wayland session (`gdctl` available).
- The Titan LCD connected over DisplayPort.
- Rust 1.95+ to build.
- Optional: an NVIDIA GPU driver (`nvidia-smi`/NVML) for GPU metrics.

## Build

```bash
cargo build --release
./target/release/titan-lcd doctor
```

## Installation

Prebuilt Debian packages are published on
[GitHub Releases](https://github.com/suarez605/titan-lcd/releases) for `amd64`
(Debian 12 and Ubuntu 24.04 or later):

```bash
wget https://github.com/suarez605/titan-lcd/releases/download/<tag>/titan-lcd_<version>_amd64.deb
wget https://github.com/suarez605/titan-lcd/releases/download/<tag>/SHA256SUMS

sha256sum -c SHA256SUMS
sudo apt install ./titan-lcd_<version>_amd64.deb

titan-lcd doctor
```

Replace `<tag>` and `<version>` with the release you want, for example tag
`v0.1.0` and version `0.1.0-1`. Builds tagged `vX.Y.Z-dev.N` are development
prereleases; they are kept as draft releases and are not marked as Latest.

Development package filenames use `-` where the Debian version uses `~`
(GitHub release asset names cannot contain `~`), so
`titan-lcd_0.1.0-dev.1-1_amd64.deb` installs Debian version `0.1.0~dev.1-1`.
The `~` in the version is what keeps `apt` upgrading a development build to
the final release.

## Usage

```bash
titan-lcd doctor                          # check the environment
titan-lcd outputs                         # list DRM outputs
titan-lcd sensors                         # list hwmon + NVIDIA + /proc readings
titan-lcd output setup --connector DP-3   # verify the setup command (no changes)
titan-lcd output setup --connector DP-3 --apply   # enable the LCD as a monitor
titan-lcd run --config config.example.toml        # start the dashboard
```

`output setup` prints the exact `gdctl set` command it would run. Without
`--apply` it only verifies the configuration; with `--apply` it enables the
Titan as a logical monitor (placed to the right of your current desktop) and
keeps every other monitor untouched.

## Configuration

Copy `config.example.toml` to `./config.toml` or
`~/.config/titan-lcd/config.toml`. If no file is found, defaults with
automatic detection are used (coretemp CPU package, NVIDIA GPU, up to two
NVMe drives).

Schema version 1 divides the dashboard into three slots (`0`, `1` and `2`).
Each slot holds exactly one `digital_clock`, `temperature` or `empty` widget.

```toml
config_version = 1

[display]
connector = "DP-3"       # empty = EDID autodetection
mode = "fullscreen"      # "lease" arrives in a later phase
rotation = 0             # 0 | 90 | 180 | 270
preset = "overview"

[[widgets]]
slot = 0
kind = "digital_clock"
options = { format = "24h" }   # "24h" | "12h"

[[widgets]]
slot = 1
kind = "temperature"

[[widgets.sensors]]
id = "cpu"               # unique, non-empty
kind = "hwmon"           # "hwmon" | "nvidia"
chip = "coretemp"
label = "Package id 0"
title = "CPU"
# device = "02:00.0"     # optional PCI hint to disambiguate

[[widgets]]
slot = 2
kind = "empty"           # explicit blank slot
```

Configuration rules:

- `config_version` must be `1`; unknown schema versions fail with a clear
  error.
- Exactly the slots `0`, `1` and `2` must appear once each. A blank slot is
  declared explicitly with `kind = "empty"`.
- `temperature` carries exactly one sensor, `digital_clock` carries only
  `options`, and `empty` carries neither.
- Unknown or misspelled fields are rejected with an error instead of being
  silently ignored.
- Legacy files without `config_version` using `[clock]` and `[[metrics]]` are
  still accepted and migrated to the clock plus at most two sensors in
  declaration order. A legacy file with more than two metrics is rejected with
  an explanation instead of silently dropping sensors.
- While the widget engine is being introduced, the renderer keeps the current
  overview layout (single clock plus sensor cards) regardless of slot order,
  and a composition without a clock shows the default 24h clock.

## Notes

- The window opens fullscreen on the Titan output only. If the compositor
  does not expose that output, startup aborts instead of covering your main
  monitor.
- Sensor discovery reads `/sys/class/hwmon`; GPU metrics use NVML with an
  `nvidia-smi` fallback.
- The dashboard does not control the pump, fans or RGB of the cooler; that
  goes through the iCUE LINK USB hub and is out of scope.

## Development and releases

Stable code will live on `main`; ongoing work will be integrated on `develop`
through one feature branch and pull request per issue. The release automation
being introduced in phase 2 will build and test Debian packages on GitHub
Actions and create draft development prereleases. Public releases will be
created after the phase PR into `main` and a `production` approval.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the ticket workflow,
[docs/DEVELOPMENT_PLAN.md](docs/DEVELOPMENT_PLAN.md) for the roadmap and
[docs/RELEASE_PROCESS.md](docs/RELEASE_PROCESS.md) for versioning and release
automation.

## License

[MIT](LICENSE)
