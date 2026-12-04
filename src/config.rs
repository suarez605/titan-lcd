use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};
use crate::providers::hwmon::{self, HwmonSelector};

pub mod schema;

pub const TITAN_MODE: &str = "720x1280@59.710";
pub const TITAN_PRODUCT_HINT: &str = "iCUE LINK";

/// Upper bound for configuration files; the dashboard never needs more.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricKind {
    /// Thermal sensor exposed by the kernel in `/sys/class/hwmon`.
    Hwmon,
    /// NVIDIA graphics card queried through NVML.
    Nvidia,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricCfg {
    /// Stable widget identifier, used in messages and the UI.
    pub id: String,
    pub kind: MetricKind,
    /// Text shown as the card header.
    pub title: String,
    /// hwmon chip name, for example `coretemp` or `nvme`.
    #[serde(default)]
    pub chip: Option<String>,
    /// hwmon sensor label, for example `Package id 0`.
    #[serde(default)]
    pub label: Option<String>,
    /// Substring of the PCI device path, for example `02:00.0`.
    #[serde(default)]
    pub device: Option<String>,
}

impl MetricCfg {
    pub fn hwmon_selector(&self) -> Result<HwmonSelector> {
        match &self.kind {
            MetricKind::Hwmon => {
                let chip = self
                    .chip
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AppError::Config(format!(
                            "hwmon metric `{}` requires the `chip` field",
                            self.id
                        ))
                    })?;
                let label = self
                    .label
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AppError::Config(format!(
                            "hwmon metric `{}` requires the `label` field",
                            self.id
                        ))
                    })?;
                Ok(HwmonSelector {
                    chip: chip.to_string(),
                    label: label.to_string(),
                    device: self.device.clone(),
                })
            }
            MetricKind::Nvidia => Err(AppError::Config(format!(
                "metric `{}` is of kind nvidia and does not use an hwmon selector",
                self.id
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayCfg {
    /// DRM connector of the Titan. Empty = EDID autodetection.
    #[serde(default)]
    pub connector: String,
    /// Only `fullscreen` for now; `lease` is planned as an experimental option.
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub rotation: u16,
    #[serde(default = "default_preset")]
    pub preset: String,
}

fn default_mode() -> String {
    "fullscreen".to_string()
}

fn default_preset() -> String {
    "overview".to_string()
}

impl Default for DisplayCfg {
    fn default() -> Self {
        Self {
            connector: String::new(),
            mode: default_mode(),
            rotation: 0,
            preset: default_preset(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockCfg {
    /// `24h` or `12h`.
    #[serde(default = "default_clock_format")]
    pub format: String,
}

fn default_clock_format() -> String {
    "24h".to_string()
}

impl Default for ClockCfg {
    fn default() -> Self {
        Self {
            format: default_clock_format(),
        }
    }
}

/// Runtime view of the configuration used by the dashboard.
///
/// The three-slot [`schema::Composition`] is the canonical configuration. This
/// type keeps the single-clock, metric-list projection consumed by the legacy
/// renderer until the widget engine lands (#2–#4).
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub display: DisplayCfg,
    pub clock: ClockCfg,
    pub metrics: Vec<MetricCfg>,
    /// Legacy configurations without `[[metrics]]` complete the metric list
    /// through sensor auto-discovery. Explicitly empty slots never enable it.
    pub auto_detect_metrics: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            display: DisplayCfg::default(),
            clock: ClockCfg::default(),
            metrics: Vec::new(),
            auto_detect_metrics: true,
        }
    }
}

impl Config {
    /// Looks for the configuration in `--config`, `./config.toml` and
    /// `$XDG_CONFIG_HOME/titan-lcd/config.toml`.
    pub fn load(explicit: Option<&Path>) -> Result<Self> {
        let candidates: Vec<PathBuf> = match explicit {
            Some(p) => vec![p.to_path_buf()],
            None => {
                let mut v = vec![PathBuf::from("config.toml")];
                if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
                    v.push(PathBuf::from(xdg).join("titan-lcd").join("config.toml"));
                } else if let Ok(home) = std::env::var("HOME") {
                    v.push(
                        PathBuf::from(home)
                            .join(".config")
                            .join("titan-lcd")
                            .join("config.toml"),
                    );
                }
                v
            }
        };

        for path in &candidates {
            if path.is_file() {
                return Self::load_file(path);
            }
        }

        match explicit {
            Some(p) => Err(AppError::Config(format!(
                "configuration file {} does not exist",
                p.display()
            ))),
            None => Ok(Config::default()),
        }
    }

    pub fn load_file(path: &Path) -> Result<Self> {
        let mut text = String::new();
        std::fs::File::open(path)
            .map_err(|e| crate::error::io_err(path, e))?
            .take(MAX_CONFIG_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|e| crate::error::io_err(path, e))?;
        if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_CONFIG_BYTES {
            return Err(AppError::Config(format!(
                "configuration file {} exceeds the {} KiB size limit",
                path.display(),
                MAX_CONFIG_BYTES / 1024
            )));
        }
        let composition = schema::parse(&text, path)?;
        Ok(Self::from_composition(composition))
    }

    /// Projects a validated three-slot composition onto the legacy renderer
    /// model: one clock and a flat metric list in slot order.
    fn from_composition(composition: schema::Composition) -> Self {
        let clock = composition
            .widgets
            .iter()
            .find_map(|widget| match widget.kind {
                schema::WidgetKind::DigitalClock => {
                    Some(widget.options.clone().unwrap_or_default())
                }
                schema::WidgetKind::Empty | schema::WidgetKind::Temperature => None,
            })
            .unwrap_or_default();
        let metrics = composition
            .widgets
            .iter()
            .flat_map(|widget| widget.sensors.iter().cloned())
            .collect();
        Self {
            display: composition.display,
            clock,
            metrics,
            auto_detect_metrics: composition.auto_detect_metrics,
        }
    }

    /// Completes the metric list with automatic discovery when the user has not
    /// defined any and the configuration allows it.
    pub fn resolved_metrics(&mut self, hwmon_root: &Path) -> Vec<MetricCfg> {
        if !self.metrics.is_empty() || !self.auto_detect_metrics {
            return self.metrics.clone();
        }
        self.metrics = default_metrics(hwmon_root);
        self.metrics.clone()
    }
}

/// Default metrics: CPU (coretemp), NVIDIA GPU and up to two NVMe drives.
pub fn default_metrics(hwmon_root: &Path) -> Vec<MetricCfg> {
    let mut metrics = vec![
        MetricCfg {
            id: "cpu".into(),
            kind: MetricKind::Hwmon,
            title: "CPU".into(),
            chip: Some("coretemp".into()),
            label: Some("Package id 0".into()),
            device: None,
        },
        MetricCfg {
            id: "gpu".into(),
            kind: MetricKind::Nvidia,
            title: "GPU".into(),
            chip: None,
            label: None,
            device: None,
        },
    ];

    let mut nvme_seen = 0;
    for reading in hwmon::discover(hwmon_root) {
        if reading.name == "nvme" && reading.label == "Composite" && nvme_seen < 2 {
            nvme_seen += 1;
            metrics.push(MetricCfg {
                id: format!("nvme{nvme_seen}"),
                kind: MetricKind::Hwmon,
                title: format!("NVMe {nvme_seen}"),
                chip: Some("nvme".into()),
                label: Some("Composite".into()),
                device: reading.device,
            });
        }
    }
    metrics
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/config")
            .join(name)
    }

    fn hwmon_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hwmon")
    }

    #[test]
    fn loads_shipped_example_configuration() {
        let cfg =
            Config::load_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("config.example.toml"))
                .unwrap();
        assert_eq!(cfg.clock.format, "24h");
        assert_eq!(cfg.metrics.len(), 2);
        assert!(!cfg.auto_detect_metrics);
    }

    #[test]
    fn projects_legacy_fixture_onto_runtime_view() {
        let cfg = Config::load_file(&fixture_path("legacy-metrics.toml")).unwrap();
        assert_eq!(cfg.clock.format, "12h");
        assert_eq!(cfg.display.rotation, 90);
        let ids: Vec<&str> = cfg
            .metrics
            .iter()
            .map(|metric| metric.id.as_str())
            .collect();
        assert_eq!(ids, vec!["cpu", "gpu"]);
    }

    #[test]
    fn legacy_config_without_metrics_discovers_sensors() {
        let composition =
            schema::parse("[clock]\nformat = \"24h\"\n", Path::new("test.toml")).unwrap();
        let mut cfg = Config::from_composition(composition);
        let metrics = cfg.resolved_metrics(&hwmon_root());
        assert!(metrics.iter().any(|metric| metric.id == "cpu"));
    }

    #[test]
    fn explicit_empty_slots_do_not_discover_sensors() {
        let composition = schema::parse(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
            Path::new("test.toml"),
        )
        .unwrap();
        let mut cfg = Config::from_composition(composition);
        let metrics = cfg.resolved_metrics(&hwmon_root());
        assert!(metrics.is_empty());
    }

    #[test]
    fn rejects_oversized_configuration_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-config-oversized.toml");
        std::fs::write(&path, "x".repeat(MAX_CONFIG_BYTES as usize + 1)).unwrap();
        let err = Config::load_file(&path).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(err.to_string().contains("size limit"));
    }
}
