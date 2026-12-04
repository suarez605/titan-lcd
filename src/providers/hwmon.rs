use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, Result};

/// Selector for an hwmon thermal sensor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwmonSelector {
    /// Value of the `name` file, for example `coretemp`.
    pub chip: String,
    /// Value of the `tempN_label` file, for example `Package id 0`.
    pub label: String,
    /// Optional substring of the PCI device path (`02:00.0`).
    pub device: Option<String>,
}

/// Thermal reading discovered in `/sys/class/hwmon`.
#[derive(Debug, Clone, PartialEq)]
pub struct HwmonReading {
    /// Chip name (`name`).
    pub name: String,
    /// Substring of the device PCI path, when the `device` symlink exists.
    pub device: Option<String>,
    /// Sensor label (`tempN_label`).
    pub label: String,
    /// Temperature in degrees Celsius.
    pub value_c: f64,
    pub input_path: PathBuf,
}

/// Discovers every thermal sensor in an hwmon tree.
///
/// `root` normally points to `/sys/class/hwmon`, but tests use local fixtures
/// with the same structure.
pub fn discover(root: &Path) -> Vec<HwmonReading> {
    let mut readings = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return readings;
    };

    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    for dir in dirs {
        let name = read_trimmed(&dir.join("name")).unwrap_or_default();
        let device = device_hint(&dir);
        let mut inputs: Vec<(u32, PathBuf)> = Vec::new();
        if let Ok(files) = fs::read_dir(&dir) {
            for file in files.flatten() {
                let fname = file.file_name().to_string_lossy().to_string();
                if let Some(num) = fname
                    .strip_prefix("temp")
                    .and_then(|s| s.strip_suffix("_input"))
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    inputs.push((num, file.path()));
                }
            }
        }
        inputs.sort_by_key(|(num, _)| *num);

        for (num, input_path) in inputs {
            let label = read_trimmed(&dir.join(format!("temp{num}_label")))
                .unwrap_or_else(|| format!("temp{num}"));
            let raw = read_trimmed(&input_path).unwrap_or_default();
            let milli: f64 = raw.parse().unwrap_or(0.0);
            readings.push(HwmonReading {
                name: name.clone(),
                device: device.clone(),
                label,
                value_c: milli / 1000.0,
                input_path,
            });
        }
    }
    readings
}

/// Reads the temperature of a specific sensor, or an error when unavailable.
pub fn read_selected(root: &Path, selector: &HwmonSelector) -> Result<f64> {
    let readings = discover(root);
    let mut matches = readings.iter().filter(|r| {
        r.name == selector.chip
            && r.label == selector.label
            && match (&selector.device, &r.device) {
                (Some(want), Some(have)) => have.contains(want.as_str()),
                (Some(_), None) => false,
                (None, _) => true,
            }
    });

    let reading = matches.next().ok_or_else(|| {
        AppError::Config(format!(
            "hwmon sensor not found: chip={:?} label={:?} device={:?}",
            selector.chip, selector.label, selector.device
        ))
    })?;

    if matches.next().is_some() {
        return Err(AppError::Config(format!(
            "ambiguous hwmon sensor: chip={:?} label={:?} matches several devices; add `device`",
            selector.chip, selector.label
        )));
    }
    Ok(reading.value_c)
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Extracts a PCI hint (`02:00.0`) from the hwmon device.
///
/// The canonical path (which contains the real sysfs PCI BDF) is preferred;
/// if it cannot be resolved, the raw target of the `device` symlink is used.
fn device_hint(dir: &Path) -> Option<String> {
    let device = dir.join("device");
    if let Ok(canonical) = fs::canonicalize(&device) {
        let text = canonical.to_string_lossy().to_string();
        if let Some(bdf) = pci_bdf_from_path(&text) {
            return Some(bdf);
        }
    }
    let link = fs::read_link(&device).ok()?;
    let text = link.to_string_lossy().to_string();
    let token = text.rsplit('/').next().unwrap_or(&text).to_string();
    match token.matches(':').count() {
        // `0000:02:00.0` -> `02:00.0`.
        2 => Some(token.split_once(':')?.1.to_string()),
        // `02:00.0` is already the short form.
        1 => Some(token),
        // Tokens without a BDF shape (e.g. `nvme0`) are not useful hints.
        _ => None,
    }
}

/// Finds the most specific PCI BDF (`0000:02:00.0` -> `02:00.0`) in a path.
fn pci_bdf_from_path(path: &str) -> Option<String> {
    // The last token with a BDF shape is used so intermediate sysfs bridges
    // in the path are ignored.
    path.split('/')
        .rfind(|token| token.matches(':').count() == 2)
        .and_then(|token| token.split_once(':'))
        .map(|(_, bdf)| bdf.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hwmon")
    }

    #[test]
    fn discovers_fixture_sensors() {
        let readings = discover(&fixtures_root());
        assert!(readings.len() >= 3, "readings: {readings:?}");

        let cpu = readings
            .iter()
            .find(|r| r.name == "coretemp" && r.label == "Package id 0")
            .unwrap();
        assert!((cpu.value_c - 32.0).abs() < 0.001);

        let nvme = readings
            .iter()
            .filter(|r| r.name == "nvme" && r.label == "Composite")
            .collect::<Vec<_>>();
        assert_eq!(nvme.len(), 2);
    }

    #[test]
    fn reads_selected_with_device_disambiguation() {
        let selector = HwmonSelector {
            chip: "nvme".into(),
            label: "Composite".into(),
            device: Some("04:00.0".into()),
        };
        let value = read_selected(&fixtures_root(), &selector).unwrap();
        assert!((value - 36.9).abs() < 0.001);
    }

    #[test]
    fn ambiguous_sensor_without_device_is_rejected() {
        let selector = HwmonSelector {
            chip: "nvme".into(),
            label: "Composite".into(),
            device: None,
        };
        assert!(read_selected(&fixtures_root(), &selector).is_err());
    }

    #[test]
    fn missing_sensor_is_error() {
        let selector = HwmonSelector {
            chip: "nope".into(),
            label: "nope".into(),
            device: None,
        };
        assert!(read_selected(&fixtures_root(), &selector).is_err());
    }
}
