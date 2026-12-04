//! DRM output detection in `/sys/class/drm` and guided GNOME desktop setup
//! through `gdctl`.

pub mod edid;
pub mod fullscreen;
pub mod gnome;

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{TITAN_MODE, TITAN_PRODUCT_HINT};
use crate::error::{AppError, Result};
use crate::model::DrmConnector;

pub const DRM_ROOT: &str = "/sys/class/drm";

/// Lists the system's DRM outputs.
pub fn scan(root: &Path) -> Vec<DrmConnector> {
    let mut connectors = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return connectors;
    };

    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let dir_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => name.to_string(),
            None => continue,
        };
        // Only connectors like `card0-DP-3`, `card0-HDMI-A-1`, etc.
        let Some((card, name)) = dir_name.split_once('-') else {
            continue;
        };
        if !card.starts_with("card") || name.is_empty() {
            continue;
        }
        let name = name.to_string();
        let status = read_trimmed(&path.join("status")).unwrap_or_else(|| "unknown".into());
        let enabled = read_trimmed(&path.join("enabled"))
            .map(|v| v == "enabled")
            .unwrap_or(false);
        let modes_raw = read_trimmed(&path.join("modes")).unwrap_or_default();
        let modes: Vec<String> = modes_raw
            .split_whitespace()
            .map(|m| m.to_string())
            .collect();

        let edid_raw = fs::read(path.join("edid")).unwrap_or_default();
        let product = edid::parse(&edid_raw).map(|info| info.product);

        connectors.push(DrmConnector {
            name,
            status,
            enabled,
            modes,
            product,
        });
    }
    connectors
}

/// Finds the Titan LCD output.
///
/// If `preferred` (the `display.connector` value) is set, it must match a
/// connected connector exactly. Otherwise detection relies on the EDID
/// (`iCUE LINK`) or the native `720x1280` mode.
pub fn find_titan<'a>(
    connectors: &'a [DrmConnector],
    preferred: Option<&str>,
) -> Result<&'a DrmConnector> {
    if let Some(name) = preferred.filter(|s| !s.is_empty()) {
        return connectors
            .iter()
            .find(|c| c.name == name && c.status == "connected")
            .ok_or_else(|| AppError::OutputNotFound(name.to_string()));
    }

    connectors
        .iter()
        .find(|c| {
            c.status == "connected"
                && (c
                    .product
                    .as_deref()
                    .map(|p| p.contains(TITAN_PRODUCT_HINT))
                    .unwrap_or(false)
                    || c.supports_mode("720x1280"))
        })
        .ok_or_else(|| {
            AppError::OutputNotFound(
                "no connector with an iCUE LINK EDID or 720x1280 mode".to_string(),
            )
        })
}

/// Checks that the output exists, is connected and enabled as a monitor.
pub fn require_enabled(connector: &DrmConnector) -> Result<()> {
    if connector.status != "connected" {
        return Err(AppError::OutputNotFound(format!(
            "{} ({})",
            connector.name, connector.status
        )));
    }
    if !connector.enabled {
        return Err(AppError::OutputDisabled(connector.name.clone()));
    }
    Ok(())
}

/// Auxiliary check for the `doctor` command: native mode present.
pub fn has_native_mode(connector: &DrmConnector) -> bool {
    connector
        .modes
        .iter()
        .any(|m| m.starts_with("720x1280") || m == TITAN_MODE)
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Default path of the DRM tree.
pub fn default_drm_root() -> PathBuf {
    PathBuf::from(DRM_ROOT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connector(name: &str, product: Option<&str>, mode: Option<&str>) -> DrmConnector {
        let mut modes = vec!["1920x1080".to_string()];
        if let Some(mode) = mode {
            modes.push(mode.to_string());
        }
        DrmConnector {
            name: name.into(),
            status: "connected".into(),
            enabled: true,
            modes,
            product: product.map(|p| p.to_string()),
        }
    }

    #[test]
    fn finds_titan_by_product() {
        let list = vec![
            connector("DP-1", Some("LG Ultra HD"), None),
            connector("DP-3", Some("iCUE LINK 5''"), Some("720x1280")),
        ];
        let titan = find_titan(&list, None).unwrap();
        assert_eq!(titan.name, "DP-3");
    }

    #[test]
    fn finds_titan_by_mode() {
        let list = vec![
            connector("DP-1", Some("LG Ultra HD"), None),
            connector("DP-3", None, Some("720x1280")),
        ];
        let titan = find_titan(&list, None).unwrap();
        assert_eq!(titan.name, "DP-3");
    }

    #[test]
    fn preferred_connector_wins() {
        let list = vec![
            connector("DP-1", Some("iCUE LINK 5''"), Some("720x1280")),
            connector("DP-3", Some("iCUE LINK 5''"), Some("720x1280")),
        ];
        let titan = find_titan(&list, Some("DP-3")).unwrap();
        assert_eq!(titan.name, "DP-3");
    }

    #[test]
    fn preferred_connector_must_exist() {
        let list = vec![connector("DP-1", Some("iCUE LINK 5''"), None)];
        assert!(find_titan(&list, Some("DP-3")).is_err());
    }
}
