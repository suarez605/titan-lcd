//! GNOME/Mutter integration through `gdctl`.
//!
//! Used to find out how the desktop is configured and to generate the command
//! that enables the Titan as a logical monitor **without touching the others**.

use std::collections::HashSet;
use std::process::Command;

use crate::error::{AppError, Result};

/// A Mutter logical monitor (one or more connectors sharing the same geometry).
#[derive(Debug, Clone, PartialEq)]
pub struct LogicalMonitor {
    pub connectors: Vec<String>,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub primary: bool,
    pub transform: String,
}

/// Current state of the display configuration.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub logicals: Vec<LogicalMonitor>,
    /// Current mode of each connector (`DP-1` -> `3840x2160@59.997`).
    pub current_modes: Vec<(String, String)>,
    /// All modes exposed by `gdctl` for each connector.
    pub available_modes: Vec<(String, Vec<String>)>,
}

impl Layout {
    /// Rightmost connector, useful to place the Titan next to it.
    ///
    /// The visible width of a logical monitor is `dimensions / scale`; a 90/270
    /// transform swaps width and height. The computation is done in i64 to
    /// avoid overflowing on extreme `gdctl` positions.
    pub fn rightmost_connector(&self) -> Option<String> {
        self.logicals
            .iter()
            .max_by_key(|lm| {
                let (mut width, height) = lm
                    .connectors
                    .first()
                    .and_then(|c| {
                        self.current_modes
                            .iter()
                            .find(|(name, _)| name == c)
                            .map(|(_, mode)| mode_dims(mode))
                    })
                    .unwrap_or((0, 0));
                if lm.transform.ends_with("90") || lm.transform.ends_with("270") {
                    width = height;
                }
                let logical_width = (f64::from(width) / lm.scale).round() as i64;
                i64::from(lm.x) + logical_width
            })
            .and_then(|lm| lm.connectors.first().cloned())
    }

    /// Removes the given connector from the monitors that will be preserved
    /// (it is re-added as a new monitor afterwards).
    pub fn without_connector(&self, connector: &str) -> Layout {
        let mut logicals = Vec::new();
        for lm in &self.logicals {
            let connectors: Vec<String> = lm
                .connectors
                .iter()
                .filter(|name| name.as_str() != connector)
                .cloned()
                .collect();
            if connectors.is_empty() {
                continue;
            }
            logicals.push(LogicalMonitor {
                connectors,
                ..lm.clone()
            });
        }
        Layout {
            logicals,
            current_modes: self.current_modes.clone(),
            available_modes: self.available_modes.clone(),
        }
    }

    /// Picks the exact mode that `gdctl` accepts for `connector`.
    ///
    /// `hint` is the mode requested by the user (`720x1280@59.710`); if it is
    /// not available, the first one with the same resolution is taken.
    pub fn mode_for(&self, connector: &str, hint: &str) -> String {
        let modes = self
            .available_modes
            .iter()
            .find(|(name, _)| name == connector)
            .map(|(_, modes)| modes.as_slice())
            .unwrap_or(&[]);
        if modes.iter().any(|m| m == hint) {
            return hint.to_string();
        }
        let resolution = hint.split('@').next().unwrap_or(hint);
        if let Some(found) = modes.iter().find(|m| m.starts_with(resolution)) {
            return found.clone();
        }
        hint.to_string()
    }

    /// Checks that the capture is internally consistent.
    ///
    /// If `gdctl show` returns a partial structure, applying a configuration
    /// built from it would turn off the user's monitors. When in doubt, abort.
    pub fn validate(&self) -> Result<()> {
        let mut seen: HashSet<String> = HashSet::new();
        for lm in &self.logicals {
            if lm.connectors.is_empty() {
                return Err(AppError::Gnome(
                    "logical monitor without connectors in the gdctl capture".into(),
                ));
            }
            for name in &lm.connectors {
                if !seen.insert(name.clone()) {
                    return Err(AppError::Gnome(format!(
                        "connector `{name}` appears in several logical monitors"
                    )));
                }
            }
        }
        for (name, _) in &self.current_modes {
            if !seen.contains(name) {
                return Err(AppError::Gnome(format!(
                    "connector `{name}` has an active mode but does not appear in any logical monitor; incomplete gdctl capture"
                )));
            }
        }
        Ok(())
    }
}

/// Captures the current configuration by running `gdctl show --verbose`.
pub fn capture() -> Result<Layout> {
    let output = Command::new("gdctl")
        .args(["show", "--verbose"])
        .output()
        .map_err(|e| AppError::Gnome(format!("failed to run gdctl: {e}")))?;
    if !output.status.success() {
        return Err(AppError::Gnome(format!(
            "gdctl show failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_show(&text)
}

/// Parses the tree-shaped output of `gdctl show`.
pub fn parse_show(text: &str) -> Result<Layout> {
    let mut layout = Layout::default();
    let mut available_modes: Vec<(String, Vec<String>)> = Vec::new();
    #[derive(PartialEq)]
    enum Section {
        None,
        Monitors,
        Logical,
    }
    let mut section = Section::None;
    let mut current_connector: Option<String> = None;
    let mut mode_candidate: Option<String> = None;
    let mut current_logical: Option<LogicalMonitor> = None;

    for raw_line in text.lines() {
        let line = strip_tree(raw_line);

        if line == "Monitors:" {
            section = Section::Monitors;
            continue;
        }
        if line == "Logical monitors:" {
            section = Section::Logical;
            continue;
        }

        match section {
            Section::Monitors => {
                if let Some(rest) = line.strip_prefix("Monitor ") {
                    let name = rest.split(" (").next().unwrap_or("").trim();
                    current_connector = Some(name.to_string());
                    available_modes.push((name.to_string(), Vec::new()));
                    mode_candidate = None;
                } else if is_mode(line) {
                    let mode = normalize_mode(line);
                    mode_candidate = Some(mode.clone());
                    if let Some(connector) = current_connector.clone() {
                        if let Some((_, modes)) = available_modes
                            .iter_mut()
                            .find(|(name, _)| name == &connector)
                        {
                            modes.push(mode);
                        }
                    }
                } else if line.contains("is-current") && line.contains("yes") {
                    if let (Some(connector), Some(mode)) =
                        (current_connector.clone(), mode_candidate.clone())
                    {
                        layout.current_modes.push((connector, mode));
                    }
                }
            }
            Section::Logical => {
                if line.starts_with("Logical monitor #") {
                    if let Some(lm) = current_logical.take() {
                        layout.logicals.push(lm);
                    }
                    current_logical = Some(LogicalMonitor {
                        connectors: Vec::new(),
                        x: 0,
                        y: 0,
                        scale: 1.0,
                        primary: false,
                        transform: "normal".into(),
                    });
                } else if let Some(rest) = line.strip_prefix("Position: ") {
                    if let Some(lm) = current_logical.as_mut() {
                        let (x, y) = parse_position(rest);
                        lm.x = x;
                        lm.y = y;
                    }
                } else if let Some(rest) = line.strip_prefix("Scale: ") {
                    if let Some(lm) = current_logical.as_mut() {
                        let scale: f64 = rest.trim().parse().unwrap_or(1.0);
                        if !scale.is_finite() || scale <= 0.0 {
                            return Err(AppError::Gnome(format!(
                                "invalid scale `{}` in the gdctl capture",
                                rest.trim()
                            )));
                        }
                        lm.scale = scale;
                    }
                } else if let Some(rest) = line.strip_prefix("Primary: ") {
                    if let Some(lm) = current_logical.as_mut() {
                        lm.primary = rest.trim() == "yes";
                    }
                } else if let Some(rest) = line.strip_prefix("Transform: ") {
                    if let Some(lm) = current_logical.as_mut() {
                        lm.transform = rest.trim().to_string();
                    }
                } else if let Some(connector) = connector_name(line) {
                    match current_logical.as_mut() {
                        Some(lm) => lm.connectors.push(connector),
                        None => {
                            // A connector outside a logical monitor betrays a
                            // structure we cannot interpret: abort so the
                            // user's monitors are not turned off.
                            return Err(AppError::Gnome(format!(
                                "connector `{connector}` appears outside a logical monitor; unrecognized gdctl capture"
                            )));
                        }
                    }
                }
            }
            Section::None => {}
        }
    }

    if let Some(lm) = current_logical.take() {
        layout.logicals.push(lm);
    }
    layout.available_modes = available_modes;

    if layout.logicals.is_empty() {
        return Err(AppError::Gnome(
            "could not parse `gdctl show`; is there an active GNOME session?".into(),
        ));
    }
    layout.validate()?;
    Ok(layout)
}

/// Generates the `gdctl set` arguments to enable `connector` with `mode`,
/// preserving the rest of the configuration.
///
/// The arguments do not include `--persistent` or `--verify`; `run_enable`
/// adds them as appropriate because they are mutually exclusive.
///
/// If any preserved monitor has no known current mode the command aborts: it
/// would be unsafe to re-add it without `--mode`, since Mutter would pick the
/// preferred mode and could change the user's resolution.
pub fn build_enable_args(layout: &Layout, connector: &str, mode: &str) -> Result<Vec<String>> {
    let preserved = layout.without_connector(connector);

    // Every connector with an active mode other than the Titan must still be
    // present after filtering; otherwise the capture is inconsistent and we
    // abort so the user's monitors are not turned off.
    for (name, _) in &layout.current_modes {
        if name == connector {
            continue;
        }
        if !preserved
            .logicals
            .iter()
            .any(|lm| lm.connectors.iter().any(|c| c == name))
        {
            return Err(AppError::Gnome(format!(
                "active connector `{name}` is not preserved; inconsistent gdctl capture"
            )));
        }
    }

    let mut args = vec!["set".to_string()];

    for lm in &preserved.logicals {
        args.push("--logical-monitor".into());
        if lm.primary {
            args.push("--primary".into());
        }
        args.push("--scale".into());
        args.push(format_scale(lm.scale));
        if lm.transform != "normal" {
            args.push("--transform".into());
            args.push(lm.transform.clone());
        }
        args.push("--x".into());
        args.push(lm.x.to_string());
        args.push("--y".into());
        args.push(lm.y.to_string());
        for name in &lm.connectors {
            let Some((_, current)) = layout.current_modes.iter().find(|(c, _)| c == name) else {
                return Err(AppError::Gnome(format!(
                    "current mode of `{name}` is unknown; aborting to avoid changing its resolution"
                )));
            };
            args.push("--monitor".into());
            args.push(name.clone());
            args.push("--mode".into());
            args.push(current.clone());
        }
    }

    args.push("--logical-monitor".into());
    args.push("--scale".into());
    args.push("1".into());
    args.push("--monitor".into());
    args.push(connector.to_string());
    args.push("--mode".into());
    args.push(mode.to_string());
    if let Some(rightmost) = preserved.rightmost_connector() {
        args.push("--right-of".into());
        args.push(rightmost);
    } else {
        args.push("--x".into());
        args.push("0".into());
        args.push("--y".into());
        args.push("0".into());
    }
    Ok(args)
}

/// Verifies the command and, when `apply` is true, actually runs it.
pub fn run_enable(args: &[String], apply: bool) -> Result<String> {
    let mut verify_args = args.to_vec();
    // `--verify` goes in the global scope of `gdctl set`; it is incompatible
    // with `--persistent`, which is only used when actually applying.
    verify_args.insert(1, "--verify".into());
    let verified = Command::new("gdctl")
        .args(&verify_args)
        .output()
        .map_err(|e| AppError::Gnome(format!("failed to run gdctl: {e}")))?;
    if !verified.status.success() {
        return Err(AppError::Gnome(format!(
            "gdctl rejected the configuration: {}",
            String::from_utf8_lossy(&verified.stderr)
        )));
    }

    if !apply {
        return Ok("verified; it will be applied with --apply".to_string());
    }

    let mut apply_args = args.to_vec();
    apply_args.insert(1, "--persistent".into());
    let applied = Command::new("gdctl")
        .args(&apply_args)
        .output()
        .map_err(|e| AppError::Gnome(format!("failed to run gdctl: {e}")))?;
    if !applied.status.success() {
        return Err(AppError::Gnome(format!(
            "gdctl could not apply the configuration: {}",
            String::from_utf8_lossy(&applied.stderr)
        )));
    }
    Ok("configuration applied".to_string())
}

fn strip_tree(line: &str) -> &str {
    line.trim_start_matches(['│', ' ', '├', '└', '─'])
}
/// Recognizes a mode line (`3840x2160@59.997`, optionally with a `+vrr` suffix).
fn is_mode(line: &str) -> bool {
    let line = normalize_mode(line);
    let Some((dims, refresh)) = line.split_once('@') else {
        return false;
    };
    if refresh.contains(' ') {
        return false;
    }
    let Some((w, h)) = dims.split_once('x') else {
        return false;
    };
    w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok() && refresh.parse::<f64>().is_ok()
}

/// Strips the variable refresh suffix (`+vrr`) from a mode.
fn normalize_mode(line: &str) -> String {
    line.trim().trim_end_matches("+vrr").trim_end().to_string()
}
fn parse_position(text: &str) -> (i32, i32) {
    let inner = text.trim().trim_start_matches('(').trim_end_matches(')');
    let mut parts = inner.split(',').map(|p| p.trim());
    let x = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let y = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    (x, y)
}

fn connector_name(line: &str) -> Option<String> {
    let head = line.split(" (").next().unwrap_or("").trim();
    if head.is_empty() || head.contains(' ') {
        return None;
    }
    let (prefix, number) = head.split_once('-')?;
    if prefix.is_empty() || number.is_empty() {
        return None;
    }
    let known = matches!(
        prefix,
        "DP" | "HDMI" | "eDP" | "DVI" | "VGA" | "USB" | "Virtual"
    );
    if known
        && number
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Some(head.to_string())
    } else {
        None
    }
}

/// `(width, height)` dimensions of a mode (`3840x2160@59.997`).
fn mode_dims(mode: &str) -> (i32, i32) {
    let dims = mode.split_once('x').map(|(w, rest)| {
        let h = rest.split('@').next().unwrap_or(rest);
        (w.trim().parse().unwrap_or(0), h.trim().parse().unwrap_or(0))
    });
    dims.unwrap_or((0, 0))
}

fn format_scale(scale: f64) -> String {
    if (scale - scale.round()).abs() < 1e-6 {
        format!("{}", scale.round() as i32)
    } else {
        format!("{scale}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/gdctl-show.txt"),
        )
        .unwrap()
    }

    #[test]
    fn parses_real_gdctl_output() {
        let layout = parse_show(&fixture()).unwrap();

        assert_eq!(layout.logicals.len(), 2);
        assert_eq!(layout.logicals[0].connectors, vec!["DP-1"]);
        assert_eq!((layout.logicals[0].x, layout.logicals[0].y), (0, 0));
        assert_eq!(layout.logicals[0].scale, 1.5);

        assert_eq!(layout.logicals[1].connectors, vec!["DP-2"]);
        assert!(layout.logicals[1].primary);
        assert_eq!((layout.logicals[1].x, layout.logicals[1].y), (2560, 0));

        assert_eq!(
            layout
                .current_modes
                .iter()
                .find(|(c, _)| c == "DP-1")
                .map(|(_, m)| m.as_str()),
            Some("3840x2160@59.997")
        );
        // DP-3 is connected but not enabled, so it has no current mode.
        assert_eq!(
            layout
                .current_modes
                .iter()
                .find(|(c, _)| c == "DP-3")
                .map(|(_, m)| m.as_str()),
            None
        );
    }

    #[test]
    fn builds_enable_command_preserving_layout() {
        let layout = parse_show(&fixture()).unwrap();
        let args = build_enable_args(&layout, "DP-3", "720x1280@59.710").unwrap();
        let joined = args.join(" ");

        assert!(joined.starts_with("set "));
        assert!(joined.contains("--monitor DP-1 --mode 3840x2160@59.997"));
        assert!(joined.contains("--monitor DP-2 --mode 3840x2160@59.997"));
        assert!(joined.contains("--primary"));
        assert!(joined.contains("--monitor DP-3 --mode 720x1280@59.710"));
        assert!(joined.contains("--right-of DP-2"));
        assert!(!joined.contains("--persistent"));
        assert!(!joined.contains("--verify"));
        // Only two preserved monitor groups plus the new one.
        assert_eq!(args.iter().filter(|a| *a == "--logical-monitor").count(), 3);
    }

    #[test]
    fn picks_exact_mode_or_same_resolution() {
        let layout = parse_show(&fixture()).unwrap();
        assert_eq!(
            layout.mode_for("DP-3", "720x1280@59.710"),
            "720x1280@59.710"
        );
        assert_eq!(
            layout.mode_for("DP-3", "720x1280@60.000"),
            "720x1280@59.710"
        );
        assert_eq!(
            layout.mode_for("DP-3", "1280x720@60.000"),
            "1280x720@60.000"
        );
    }

    #[test]
    fn recognizes_vrr_mode_variants() {
        assert!(is_mode("3840x2160@59.997"));
        assert!(is_mode("3840x2160@59.997+vrr"));
        assert!(is_mode("3840x2160@59.997 +vrr"));
        assert!(!is_mode("Dimension: 3840x2160"));
        assert!(!is_mode("3840x2160"));
    }

    #[test]
    fn rightmost_connector_accounts_for_scale_and_transform() {
        let layout = Layout {
            logicals: vec![
                LogicalMonitor {
                    connectors: vec!["A".into()],
                    x: 0,
                    y: 0,
                    scale: 1.0,
                    primary: false,
                    transform: "normal".into(),
                },
                LogicalMonitor {
                    connectors: vec!["B".into()],
                    x: 1000,
                    y: 0,
                    scale: 2.0,
                    primary: false,
                    transform: "normal".into(),
                },
            ],
            current_modes: vec![
                ("A".into(), "3840x2160@60.000".into()),
                ("B".into(), "3840x2160@60.000".into()),
            ],
            available_modes: Vec::new(),
        };
        // A ends at 3840; B ends at 1000 + 3840/2 = 2920.
        assert_eq!(layout.rightmost_connector().as_deref(), Some("A"));
    }

    #[test]
    fn missing_current_mode_fails_closed() {
        let mut layout = parse_show(&fixture()).unwrap();
        layout
            .current_modes
            .retain(|(connector, _)| connector != "DP-2");
        let result = build_enable_args(&layout, "DP-3", "720x1280@59.710");
        assert!(result.is_err());
    }

    #[test]
    fn enable_command_is_idempotent_for_connector() {
        let layout = parse_show(&fixture()).unwrap();
        // If DP-3 were already enabled, it must not be duplicated.
        let mut layout = layout;
        layout.logicals.push(LogicalMonitor {
            connectors: vec!["DP-3".into()],
            x: 5120,
            y: 0,
            scale: 1.0,
            primary: false,
            transform: "normal".into(),
        });
        let args = build_enable_args(&layout, "DP-3", "720x1280@59.710").unwrap();
        assert_eq!(args.iter().filter(|a| *a == "--logical-monitor").count(), 3);
    }

    #[test]
    fn connector_inside_cloned_group_is_removed_from_preserved() {
        let mut layout = parse_show(&fixture()).unwrap();
        layout.logicals.push(LogicalMonitor {
            connectors: vec!["DP-3".into(), "DP-2".into()],
            x: 5120,
            y: 0,
            scale: 1.0,
            primary: false,
            transform: "normal".into(),
        });
        let preserved = layout.without_connector("DP-3");
        assert_eq!(preserved.logicals.len(), 3);
        let group = preserved.logicals.last().unwrap();
        assert_eq!(group.connectors, vec!["DP-2".to_string()]);
    }

    #[test]
    fn rejects_connector_outside_logical_group() {
        let text = "\
Logical monitors:
├──DP-2 (Monitor B)
└──Logical monitor #1
   ├──Position: (0, 0)
   ├──Scale: 1
   └──Monitors: (1)
       └──DP-1 (Monitor A)
";
        assert!(parse_show(text).is_err());
    }

    #[test]
    fn rejects_active_connector_missing_from_logical_monitors() {
        let text = "\
Monitors:
├──Monitor DP-1 (Monitor A)
│  ├──Modes (1)
│  │   └──1920x1080@60.000
│  │       └──Properties: (1)
│  │           └──is-current ⇒  yes

Logical monitors:
└──Logical monitor #1
   ├──Position: (0, 0)
   ├──Scale: 1
   └──Monitors: (0)
";
        assert!(parse_show(text).is_err());
    }

    #[test]
    fn rejects_invalid_scale() {
        let text = "\
Logical monitors:
└──Logical monitor #1
   ├──Position: (0, 0)
   ├──Scale: 0
   └──Monitors: (1)
       └──DP-1 (Monitor A)
";
        assert!(parse_show(text).is_err());
    }

    #[test]
    fn rejects_inconsistent_layout_in_build() {
        let layout = Layout {
            logicals: vec![LogicalMonitor {
                connectors: vec!["DP-3".into()],
                x: 0,
                y: 0,
                scale: 1.0,
                primary: false,
                transform: "normal".into(),
            }],
            current_modes: vec![("DP-1".into(), "1920x1080@60.000".into())],
            available_modes: Vec::new(),
        };
        assert!(build_enable_args(&layout, "DP-3", "720x1280@59.710").is_err());
    }

    #[test]
    fn rightmost_connector_does_not_overflow() {
        let layout = Layout {
            logicals: vec![LogicalMonitor {
                connectors: vec!["A".into()],
                x: i32::MAX,
                y: 0,
                scale: 1.0,
                primary: false,
                transform: "normal".into(),
            }],
            current_modes: vec![("A".into(), "3840x2160@60.000".into())],
            available_modes: Vec::new(),
        };
        assert_eq!(layout.rightmost_connector().as_deref(), Some("A"));
    }
}
