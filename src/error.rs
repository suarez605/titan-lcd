use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("invalid configuration: {0}")]
    Config(String),

    #[error("Titan LCD DRM output not found ({0})")]
    OutputNotFound(String),

    #[error("output {0} is connected but not enabled as a monitor; run `titan-lcd output setup --connector {0} --apply`")]
    OutputDisabled(String),

    #[error("monitor {0} is not available to the compositor; visible outputs: {1}")]
    MonitorUnavailable(String, String),

    #[error("UI error: {0}")]
    Ui(String),

    #[error("gdctl: {0}")]
    Gnome(String),

    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("failed to parse {path}: {message}")]
    Toml {
        path: PathBuf,
        /// Sanitized parser message: never includes the source document, so
        /// configuration values cannot leak through diagnostics.
        message: String,
    },
}

pub type Result<T> = std::result::Result<T, AppError>;

pub fn io_err(path: impl Into<PathBuf>, source: std::io::Error) -> AppError {
    AppError::Io {
        path: path.into(),
        source,
    }
}
