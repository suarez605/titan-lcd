use std::fmt;

/// State of the clock shown on the main card.
#[derive(Debug, Clone)]
pub struct ClockState {
    pub time: String,
    pub date: String,
}

/// Single sensor reading, already formatted for the UI.
#[derive(Debug, Clone)]
pub struct MetricSample {
    pub id: String,
    pub value: String,
    pub detail: String,
}

impl MetricSample {
    pub fn new(id: impl Into<String>, value: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for MetricSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} = {} {}", self.id, self.value, self.detail)
    }
}

/// Events emitted by the providers towards the UI thread.
#[derive(Debug, Clone)]
pub enum AppEvent {
    Clock(ClockState),
    Metric(MetricSample),
}

/// Information about a DRM output detected in `/sys/class/drm`.
#[derive(Debug, Clone)]
pub struct DrmConnector {
    /// Connector name, for example `DP-3`.
    pub name: String,
    /// `connected`, `disconnected` or `unknown`.
    pub status: String,
    /// `true` if the connector is enabled in KMS.
    pub enabled: bool,
    /// Modes exposed by the connector.
    pub modes: Vec<String>,
    /// Product name extracted from the EDID, when available.
    pub product: Option<String>,
}

impl DrmConnector {
    pub fn supports_mode(&self, mode: &str) -> bool {
        self.modes.iter().any(|m| m == mode)
    }
}
