use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};
use crate::providers::hwmon::{self, HwmonSelector};

pub const TITAN_MODE: &str = "720x1280@59.710";
pub const TITAN_PRODUCT_HINT: &str = "iCUE LINK";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricKind {
    /// Thermal sensor exposed by the kernel in `/sys/class/hwmon`.
    Hwmon,
    /// NVIDIA graphics card queried through NVML.
    Nvidia,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub display: DisplayCfg,
    #[serde(default)]
    pub clock: ClockCfg,
    #[serde(default)]
    pub metrics: Vec<MetricCfg>,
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
        let text = std::fs::read_to_string(path).map_err(|e| crate::error::io_err(path, e))?;
        let mut cfg: Config = toml::from_str(&text).map_err(|e| AppError::Toml {
            path: path.to_path_buf(),
            source: Box::new(e),
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&mut self) -> Result<()> {
        if !matches!(self.display.mode.as_str(), "fullscreen") {
            return Err(AppError::Config(format!(
                "display.mode `{}` is not supported; use `fullscreen`",
                self.display.mode
            )));
        }
        if !matches!(self.display.rotation, 0 | 90 | 180 | 270) {
            return Err(AppError::Config(format!(
                "display.rotation must be 0, 90, 180 or 270 (got {})",
                self.display.rotation
            )));
        }
        if self.display.preset != "overview" {
            return Err(AppError::Config(format!(
                "display.preset `{}` is not available; use `overview`",
                self.display.preset
            )));
        }
        if self.clock.format != "24h" && self.clock.format != "12h" {
            return Err(AppError::Config(format!(
                "clock.format must be `24h` or `12h` (got `{}`)",
                self.clock.format
            )));
        }

        let mut seen = HashSet::new();
        for metric in &self.metrics {
            if metric.id.trim().is_empty() {
                return Err(AppError::Config("metrics require a non-empty `id`".into()));
            }
            if !seen.insert(metric.id.clone()) {
                return Err(AppError::Config(format!(
                    "metric `{}` is duplicated",
                    metric.id
                )));
            }
            if metric.title.trim().is_empty() {
                return Err(AppError::Config(format!(
                    "metric `{}` requires a non-empty `title`",
                    metric.id
                )));
            }
            if metric.kind == MetricKind::Hwmon {
                metric.hwmon_selector()?;
            }
        }
        Ok(())
    }

    /// Completes the metric list with automatic discovery when the user has
    /// not defined any.
    pub fn resolved_metrics(&mut self, hwmon_root: &Path) -> Vec<MetricCfg> {
        if !self.metrics.is_empty() {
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

    fn valid_cfg() -> Config {
        Config {
            display: DisplayCfg {
                connector: "DP-3".into(),
                mode: "fullscreen".into(),
                rotation: 90,
                preset: "overview".into(),
            },
            clock: ClockCfg {
                format: "24h".into(),
            },
            metrics: vec![MetricCfg {
                id: "cpu".into(),
                kind: MetricKind::Hwmon,
                title: "CPU".into(),
                chip: Some("coretemp".into()),
                label: Some("Package id 0".into()),
                device: None,
            }],
        }
    }

    #[test]
    fn parses_example_toml() {
        let text = r#"
            [display]
            connector = "DP-3"
            mode = "fullscreen"
            rotation = 270
            preset = "overview"

            [clock]
            format = "12h"

            [[metrics]]
            id = "cpu"
            kind = "hwmon"
            chip = "coretemp"
            label = "Package id 0"
            title = "CPU"

            [[metrics]]
            id = "gpu"
            kind = "nvidia"
            title = "RTX"
        "#;
        let mut cfg: Config = toml::from_str(text).unwrap();
        cfg.validate().unwrap();
        assert_eq!(cfg.display.rotation, 270);
        assert_eq!(cfg.clock.format, "12h");
        assert_eq!(cfg.metrics.len(), 2);
        assert_eq!(cfg.metrics[1].kind, MetricKind::Nvidia);
    }

    #[test]
    fn rejects_bad_rotation() {
        let mut cfg = valid_cfg();
        cfg.display.rotation = 45;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_ids() {
        let mut cfg = valid_cfg();
        cfg.metrics.push(cfg.metrics[0].clone());
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn rejects_hwmon_without_label() {
        let mut cfg = valid_cfg();
        cfg.metrics[0].label = None;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn rejects_lease_mode() {
        let mut cfg = valid_cfg();
        cfg.display.mode = "lease".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn deliberate_ci_failure_temporary() {
        assert_eq!(
            1, 2,
            "deliberate failure to verify CI blocks broken changes"
        );
    }
}
