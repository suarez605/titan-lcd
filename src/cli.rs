use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Widget panel for the Corsair iCUE LINK Titan II RX LCD screen.
#[derive(Debug, Parser)]
#[command(name = "titan-lcd", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check the environment, the Titan output and the sensors.
    Doctor,
    /// List the detected DRM outputs.
    Outputs,
    /// List the hwmon sensors and the NVIDIA GPU.
    Sensors,
    /// Run the LCD dashboard.
    Run {
        /// TOML configuration file.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Guided setup of the Titan output.
    Output {
        #[command(subcommand)]
        command: OutputCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum OutputCommand {
    /// Enable the Titan as a logical monitor, preserving the rest of the desktop.
    Setup {
        /// DRM connector of the Titan, for example `DP-3`.
        #[arg(long, default_value = "DP-3")]
        connector: String,
        /// Native mode to apply.
        #[arg(long, default_value = crate::config::TITAN_MODE)]
        mode: String,
        /// Apply the changes; without this flag nothing is modified.
        #[arg(long)]
        apply: bool,
    },
}
