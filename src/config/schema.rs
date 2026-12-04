//! Versioned widget-composition schema and migration from the legacy format.
//!
//! Schema version 1 describes exactly three dashboard slots. A configuration
//! file without `config_version` is interpreted as the legacy `[clock]` +
//! `[[metrics]]` format and migrated to a version 1 composition.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

use super::{ClockCfg, DisplayCfg, MetricCfg, MetricKind};

/// Configuration schema version understood by this build.
pub const CONFIG_VERSION: u32 = 1;

/// Widget type selected through `kind = ...` in a slot configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    /// Leaves the slot intentionally blank.
    Empty,
    /// Time and date widget.
    DigitalClock,
    /// Temperature card fed by exactly one sensor.
    Temperature,
}

/// Widget assigned to one dashboard slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetCfg {
    /// Slot index. A composition must define exactly 0, 1 and 2.
    pub slot: i64,
    pub kind: WidgetKind,
    /// Widget-specific options; only `digital_clock` accepts them today.
    #[serde(default)]
    pub options: Option<ClockCfg>,
    /// Sensor selectors; `temperature` accepts exactly one.
    #[serde(default)]
    pub sensors: Vec<MetricCfg>,
}

/// Validated three-slot widget composition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub config_version: u32,
    #[serde(default)]
    pub display: DisplayCfg,
    /// Widgets sorted by slot after [`Composition::normalize`].
    #[serde(default)]
    pub widgets: Vec<WidgetCfg>,
    /// Legacy configurations without `[[metrics]]` discover CPU, GPU and NVMe
    /// sensors automatically. The flag keeps that behavior for the runtime
    /// projection and is never set by schema version 1, where an empty slot is
    /// always explicit.
    #[serde(skip)]
    pub auto_detect_metrics: bool,
}

impl Composition {
    fn validate(&self) -> Result<()> {
        if self.config_version != CONFIG_VERSION {
            return Err(AppError::Config(format!(
                "unsupported configuration schema version {}; this build supports version {CONFIG_VERSION}",
                self.config_version
            )));
        }

        validate_display(&self.display)?;
        validate_slots(&self.widgets)?;

        let mut clock_slots = Vec::new();
        let mut sensor_ids = HashSet::new();
        for widget in &self.widgets {
            match widget.kind {
                WidgetKind::Empty => {
                    if widget.options.is_some() || !widget.sensors.is_empty() {
                        return Err(AppError::Config(format!(
                            "empty widget in slot {} cannot define `options` or `sensors`",
                            widget.slot
                        )));
                    }
                }
                WidgetKind::DigitalClock => {
                    if !widget.sensors.is_empty() {
                        return Err(AppError::Config(format!(
                            "digital_clock widget in slot {} cannot define `sensors`",
                            widget.slot
                        )));
                    }
                    let clock = widget.options.clone().unwrap_or_default();
                    validate_clock(&clock)?;
                    clock_slots.push(widget.slot);
                }
                WidgetKind::Temperature => {
                    if widget.options.is_some() {
                        return Err(AppError::Config(format!(
                            "temperature widget in slot {} cannot define `options`",
                            widget.slot
                        )));
                    }
                    if widget.sensors.len() != 1 {
                        return Err(AppError::Config(format!(
                            "temperature widget in slot {} requires exactly one sensor (found {})",
                            widget.slot,
                            widget.sensors.len()
                        )));
                    }
                    for sensor in &widget.sensors {
                        validate_sensor(sensor, &mut sensor_ids)?;
                    }
                }
            }
        }

        if clock_slots.len() > 1 {
            let slots: Vec<String> = clock_slots.iter().map(|slot| slot.to_string()).collect();
            return Err(AppError::Config(format!(
                "only one `digital_clock` widget is supported while the legacy renderer is active (found in slots {})",
                slots.join(", ")
            )));
        }

        Ok(())
    }

    /// Fills defaulted clock options and orders widgets by slot so that
    /// equivalent documents compare equal.
    fn normalize(&mut self) {
        for widget in &mut self.widgets {
            if widget.kind == WidgetKind::DigitalClock {
                widget.options.get_or_insert_with(ClockCfg::default);
            }
        }
        self.widgets.sort_by_key(|widget| widget.slot);
    }
}

/// Parses a configuration document into a validated three-slot composition.
///
/// A document without `config_version` is migrated from the legacy format;
/// anything else than `config_version = 1` is rejected with a clear error.
pub fn parse(text: &str, path: &Path) -> Result<Composition> {
    let doc: toml::Value = toml::from_str(text).map_err(|source| toml_error(text, path, source))?;
    let table = doc
        .as_table()
        .ok_or_else(|| AppError::Config("configuration root must be a table".into()))?;

    match table.get("config_version") {
        None => {
            if table.contains_key("widgets") {
                return Err(AppError::Config(format!(
                    "`[[widgets]]` requires `config_version = {CONFIG_VERSION}`"
                )));
            }
            reject_unknown_keys(table.keys(), &["display", "clock", "metrics"])?;
            migrate_legacy(de::<LegacyConfig>(text, path)?)
        }
        Some(toml::Value::Integer(version)) if *version == i64::from(CONFIG_VERSION) => {
            for legacy_key in ["clock", "metrics"] {
                if table.contains_key(legacy_key) {
                    return Err(AppError::Config(format!(
                        "schema version {CONFIG_VERSION} configurations cannot use legacy `{legacy_key}`; use `[[widgets]]` instead"
                    )));
                }
            }
            reject_unknown_keys(table.keys(), &["config_version", "display", "widgets"])?;
            let mut composition = de::<Composition>(text, path)?;
            composition.validate()?;
            composition.normalize();
            Ok(composition)
        }
        Some(toml::Value::Integer(version)) => Err(AppError::Config(format!(
            "unsupported configuration schema version {version}; this build supports version {CONFIG_VERSION}"
        ))),
        Some(_) => Err(AppError::Config(format!(
            "`config_version` must be an integer; this build supports version {CONFIG_VERSION}"
        ))),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyConfig {
    #[serde(default)]
    display: DisplayCfg,
    #[serde(default)]
    clock: ClockCfg,
    #[serde(default)]
    metrics: Vec<MetricCfg>,
}

/// Migrates the legacy `[clock]` + `[[metrics]]` format to schema version 1.
///
/// The clock maps to slot 0 and metrics map to slots 1 and 2 in declaration
/// order. More than two metrics cannot fit and are rejected instead of being
/// truncated or reordered.
fn migrate_legacy(legacy: LegacyConfig) -> Result<Composition> {
    if legacy.metrics.len() > 2 {
        let ids: Vec<&str> = legacy
            .metrics
            .iter()
            .map(|metric| metric.id.as_str())
            .collect();
        let shown = ids.len().min(8);
        let mut id_list = ids[..shown].join(", ");
        if ids.len() > shown {
            id_list.push_str(&format!(", and {} more", ids.len() - shown));
        }
        return Err(AppError::Config(format!(
            "legacy configuration defines {} metrics ({id_list}) but the three-slot schema reserves slot 0 for the clock and only slots 1 and 2 for sensors; remove or convert metrics before upgrading",
            legacy.metrics.len(),
        )));
    }

    let LegacyConfig {
        display,
        clock,
        metrics,
    } = legacy;
    let auto_detect_metrics = metrics.is_empty();
    let mut sensors = metrics.into_iter();
    let mut widgets = vec![WidgetCfg {
        slot: 0,
        kind: WidgetKind::DigitalClock,
        options: Some(clock),
        sensors: Vec::new(),
    }];
    for slot in 1..=2i64 {
        let slot_sensors = sensors
            .next()
            .map(|sensor| vec![sensor])
            .unwrap_or_default();
        let kind = if slot_sensors.is_empty() {
            WidgetKind::Empty
        } else {
            WidgetKind::Temperature
        };
        widgets.push(WidgetCfg {
            slot,
            kind,
            options: None,
            sensors: slot_sensors,
        });
    }

    let mut composition = Composition {
        config_version: CONFIG_VERSION,
        display,
        widgets,
        auto_detect_metrics,
    };
    composition.validate()?;
    composition.normalize();
    Ok(composition)
}

fn de<'de, T: serde::de::Deserialize<'de>>(text: &'de str, path: &Path) -> Result<T> {
    toml::from_str(text).map_err(|source| toml_error(text, path, source))
}

/// Renders a parser failure with its location but without the source document,
/// so configuration values can never leak through diagnostics.
fn toml_error(text: &str, path: &Path, source: toml::de::Error) -> AppError {
    let mut message = source.message().to_string();
    if let Some(span) = source.span() {
        let offset = span.start.min(text.len());
        let prefix = &text.as_bytes()[..offset];
        let line = prefix.iter().filter(|byte| **byte == b'\n').count() + 1;
        let column = match prefix.iter().rposition(|byte| *byte == b'\n') {
            Some(last_newline) => offset - last_newline,
            None => offset + 1,
        };
        message.push_str(&format!(" at line {line}, column {column}"));
    }
    AppError::Toml {
        path: path.to_path_buf(),
        message,
    }
}

fn reject_unknown_keys<'a, I>(keys: I, allowed: &[&str]) -> Result<()>
where
    I: IntoIterator<Item = &'a String>,
{
    for key in keys {
        if !allowed.contains(&key.as_str()) {
            return Err(AppError::Config(format!(
                "unknown top-level configuration field `{key}`"
            )));
        }
    }
    Ok(())
}

fn validate_slots(widgets: &[WidgetCfg]) -> Result<()> {
    let mut seen = HashSet::new();
    for widget in widgets {
        if !(0..=2).contains(&widget.slot) {
            return Err(AppError::Config(format!(
                "widget slot {} is out of range; use slots 0, 1 and 2",
                widget.slot
            )));
        }
        if !seen.insert(widget.slot) {
            return Err(AppError::Config(format!(
                "widget slot {} is defined more than once; slots 0, 1 and 2 must appear exactly once",
                widget.slot
            )));
        }
    }
    for slot in 0..=2i64 {
        if !seen.contains(&slot) {
            return Err(AppError::Config(format!(
                "widget configuration must define exactly the slots 0, 1 and 2 (missing slot {slot})"
            )));
        }
    }
    Ok(())
}

fn validate_sensor(sensor: &MetricCfg, seen: &mut HashSet<String>) -> Result<()> {
    if sensor.id.trim().is_empty() {
        return Err(AppError::Config("sensors require a non-empty `id`".into()));
    }
    if !seen.insert(sensor.id.clone()) {
        return Err(AppError::Config(format!(
            "sensor `{}` is duplicated",
            sensor.id
        )));
    }
    if sensor.title.trim().is_empty() {
        return Err(AppError::Config(format!(
            "sensor `{}` requires a non-empty `title`",
            sensor.id
        )));
    }
    if sensor.kind == MetricKind::Hwmon {
        sensor.hwmon_selector()?;
    }
    Ok(())
}

fn validate_display(display: &DisplayCfg) -> Result<()> {
    if !matches!(display.mode.as_str(), "fullscreen") {
        return Err(AppError::Config(format!(
            "display.mode `{}` is not supported; use `fullscreen`",
            display.mode
        )));
    }
    if !matches!(display.rotation, 0 | 90 | 180 | 270) {
        return Err(AppError::Config(format!(
            "display.rotation must be 0, 90, 180 or 270 (got {})",
            display.rotation
        )));
    }
    if display.preset != "overview" {
        return Err(AppError::Config(format!(
            "display.preset `{}` is not available; use `overview`",
            display.preset
        )));
    }
    Ok(())
}

fn validate_clock(clock: &ClockCfg) -> Result<()> {
    if clock.format != "24h" && clock.format != "12h" {
        return Err(AppError::Config(format!(
            "clock.format must be `24h` or `12h` (got `{}`)",
            clock.format
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> Composition {
        parse(text, Path::new("test.toml")).expect("configuration must be accepted")
    }

    fn parse_err(text: &str) -> String {
        parse(text, Path::new("test.toml"))
            .expect_err("configuration must be rejected")
            .to_string()
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/config")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn migrates_legacy_fixture_to_equivalent_composition() {
        let migrated = parse_ok(&fixture("legacy-metrics.toml"));
        let expected = parse_ok(&fixture("v1-three-slots.toml"));
        assert_eq!(migrated, expected);
    }

    #[test]
    fn legacy_fixture_preserves_sensor_ids_in_declaration_order() {
        let migrated = parse_ok(&fixture("legacy-metrics.toml"));
        let ids: Vec<&str> = migrated.widgets[1]
            .sensors
            .iter()
            .chain(migrated.widgets[2].sensors.iter())
            .map(|sensor| sensor.id.as_str())
            .collect();
        assert_eq!(ids, vec!["cpu", "gpu"]);
    }

    #[test]
    fn legacy_fixture_preserves_clock_format() {
        let migrated = parse_ok(&fixture("legacy-metrics.toml"));
        assert_eq!(migrated.widgets[0].options.clone().unwrap().format, "12h");
    }

    #[test]
    fn migrates_legacy_without_metrics_to_clock_and_empty_slots() {
        let migrated = parse_ok("[clock]\nformat = \"12h\"\n");
        assert!(migrated.auto_detect_metrics);
        assert_eq!(migrated.widgets[0].kind, WidgetKind::DigitalClock);
        assert_eq!(migrated.widgets[1].kind, WidgetKind::Empty);
        assert_eq!(migrated.widgets[2].kind, WidgetKind::Empty);
    }

    #[test]
    fn migrates_legacy_with_one_metric_to_first_sensor_slot() {
        let migrated = parse_ok(
            r#"
            [clock]
            format = "24h"

            [[metrics]]
            id = "cpu"
            kind = "hwmon"
            chip = "coretemp"
            label = "Package id 0"
            title = "CPU"
            "#,
        );
        assert_eq!(migrated.widgets[1].kind, WidgetKind::Temperature);
        assert_eq!(migrated.widgets[2].kind, WidgetKind::Empty);
    }

    #[test]
    fn legacy_migration_enables_autodetection_only_without_metrics() {
        let with_metrics = parse_ok(&fixture("legacy-metrics.toml"));
        assert!(!with_metrics.auto_detect_metrics);
    }

    #[test]
    fn rejects_legacy_with_more_than_two_metrics() {
        let message = parse_err(&fixture("legacy-too-many-metrics.toml"));
        assert!(message.contains("defines 3 metrics"));
        assert!(message.contains("only slots 1 and 2"));
        assert!(message.contains("nvme1"));
    }

    #[test]
    fn rejects_unknown_schema_version() {
        let message = parse_err("config_version = 2\n");
        assert!(message.contains("unsupported configuration schema version 2"));
        assert!(message.contains("supports version 1"));
    }

    #[test]
    fn rejects_non_integer_schema_version() {
        let message = parse_err("config_version = \"1\"\n");
        assert!(message.contains("`config_version` must be an integer"));
    }

    #[test]
    fn rejects_widgets_without_schema_version() {
        let message = parse_err(
            r#"
            [[widgets]]
            slot = 0
            kind = "empty"
            "#,
        );
        assert!(message.contains("`[[widgets]]` requires `config_version = 1`"));
    }

    #[test]
    fn rejects_mixed_versioned_and_legacy_fields() {
        let message = parse_err(
            r#"
            config_version = 1

            [[metrics]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"
            "#,
        );
        assert!(message.contains("cannot use legacy `metrics`"));
    }

    #[test]
    fn rejects_v1_with_legacy_clock_section() {
        let message = parse_err("config_version = 1\n\n[clock]\nformat = \"24h\"\n");
        assert!(message.contains("cannot use legacy `clock`"));
    }

    #[test]
    fn rejects_unknown_top_level_field_in_legacy_config() {
        let message =
            parse_err("[display]\nconnector = \"DP-3\"\n\n[weather]\nunits = \"metric\"\n");
        assert!(message.contains("unknown top-level configuration field `weather`"));
    }

    #[test]
    fn rejects_unknown_top_level_field_in_v1_config() {
        let message = parse_err("config_version = 1\n\n[appearance]\ntheme = \"dark\"\n");
        assert!(message.contains("unknown top-level configuration field `appearance`"));
    }

    #[test]
    fn normalizes_widgets_to_slot_order() {
        let composition = parse_ok(&fixture("v1-three-slots.toml"));
        let slots: Vec<i64> = composition
            .widgets
            .iter()
            .map(|widget| widget.slot)
            .collect();
        assert_eq!(slots, vec![0, 1, 2]);
    }

    #[test]
    fn rejects_duplicate_slot() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("widget slot 0 is defined more than once"));
    }

    #[test]
    fn rejects_missing_slot() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 1
            kind = "empty"
            "#,
        );
        assert!(message.contains("missing slot 2"));
    }

    #[test]
    fn rejects_out_of_range_slot() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 3
            kind = "empty"
            "#,
        );
        assert!(message.contains("widget slot 3 is out of range"));
    }

    #[test]
    fn rejects_large_slot_with_domain_error() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 300
            kind = "empty"
            "#,
        );
        assert!(message.contains("widget slot 300 is out of range"));
    }

    #[test]
    fn accepts_explicit_empty_widget() {
        let composition = parse_ok(&fixture("v1-empty-slot.toml"));
        assert_eq!(composition.widgets[2].kind, WidgetKind::Empty);
    }

    #[test]
    fn v1_composition_never_enables_autodetection() {
        let composition = parse_ok(&fixture("v1-empty-slot.toml"));
        assert!(!composition.auto_detect_metrics);
    }

    #[test]
    fn rejects_empty_widget_with_options() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"
            options = { format = "24h" }

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("empty widget in slot 0 cannot define `options` or `sensors`"));
    }

    #[test]
    fn rejects_empty_widget_with_sensors() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("empty widget in slot 1 cannot define `options` or `sensors`"));
    }

    #[test]
    fn rejects_digital_clock_with_sensors() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "digital_clock"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("digital_clock widget in slot 0 cannot define `sensors`"));
    }

    #[test]
    fn rejects_temperature_with_options() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"
            options = { format = "24h" }

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("temperature widget in slot 0 cannot define `options`"));
    }

    #[test]
    fn rejects_temperature_without_sensor() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(
            message.contains("temperature widget in slot 0 requires exactly one sensor (found 0)")
        );
    }

    #[test]
    fn rejects_temperature_with_two_sensors() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"

            [[widgets.sensors]]
            id = "gpu"
            kind = "nvidia"
            title = "GPU"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(
            message.contains("temperature widget in slot 0 requires exactly one sensor (found 2)")
        );
    }

    #[test]
    fn rejects_unknown_widget_kind() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "weather"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("unknown variant `weather`"));
    }

    #[test]
    fn rejects_duplicate_sensor_ids() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "CPU"

            [[widgets]]
            slot = 1
            kind = "temperature"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "GPU"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("sensor `cpu` is duplicated"));
    }

    #[test]
    fn rejects_hwmon_sensor_without_label() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"

            [[widgets.sensors]]
            id = "cpu"
            kind = "hwmon"
            chip = "coretemp"
            title = "CPU"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("requires the `label` field"));
    }

    #[test]
    fn rejects_empty_sensor_title() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "temperature"

            [[widgets.sensors]]
            id = "cpu"
            kind = "nvidia"
            title = "  "

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("sensor `cpu` requires a non-empty `title`"));
    }

    #[test]
    fn rejects_invalid_clock_option_format() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "digital_clock"
            options = { format = "36h" }

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("clock.format must be `24h` or `12h`"));
    }

    #[test]
    fn rejects_multiple_digital_clock_widgets() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "digital_clock"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "digital_clock"
            options = { format = "12h" }
            "#,
        );
        assert!(message.contains("only one `digital_clock` widget is supported"));
    }

    #[test]
    fn rejects_bad_rotation() {
        let message = parse_err(
            r#"
            config_version = 1

            [display]
            rotation = 45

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
        );
        assert!(message.contains("display.rotation must be 0, 90, 180 or 270"));
    }

    #[test]
    fn rejects_lease_mode() {
        let message = parse_err(
            r#"
            config_version = 1

            [display]
            mode = "lease"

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
        );
        assert!(message.contains("display.mode `lease` is not supported"));
    }

    #[test]
    fn rejects_unknown_preset() {
        let message = parse_err(
            r#"
            config_version = 1

            [display]
            preset = "thermals"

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
        );
        assert!(message.contains("display.preset `thermals` is not available"));
    }

    #[test]
    fn rejects_unknown_widget_field() {
        let message = parse_err(
            r#"
            config_version = 1

            [[widgets]]
            slot = 0
            kind = "empty"
            sensor = "cpu"

            [[widgets]]
            slot = 1
            kind = "empty"

            [[widgets]]
            slot = 2
            kind = "empty"
            "#,
        );
        assert!(message.contains("unknown field `sensor`"));
    }

    #[test]
    fn unknown_field_errors_do_not_echo_values() {
        let message = parse_err("[display]\napi_key = \"canary-secret-value\"\n");
        assert!(!message.contains("canary-secret-value"));
    }

    #[test]
    fn syntax_errors_do_not_echo_values() {
        let message = parse_err("api_key = \"canary-secret-value\n");
        assert!(!message.contains("canary-secret-value"));
    }
}
