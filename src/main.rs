mod app;
mod cli;
mod config;
mod doctor;
mod error;
mod model;
mod output;
mod providers;

use clap::Parser;

use crate::cli::{Cli, Command, OutputCommand};
use crate::error::Result;

fn main() {
    let cli = Cli::parse();
    if let Err(err) = dispatch(cli) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn dispatch(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Doctor => doctor::run(),
        Command::Outputs => doctor::list_outputs(),
        Command::Sensors => doctor::list_sensors(),
        Command::Run { config } => run_dashboard(config.as_deref()),
        Command::Output { command } => match command {
            OutputCommand::Setup {
                connector,
                mode,
                apply,
            } => setup_output(&connector, &mode, apply),
        },
    }
}

fn run_dashboard(config_path: Option<&std::path::Path>) -> Result<()> {
    let mut cfg = config::Config::load(config_path)?;
    cfg.resolved_metrics(std::path::Path::new(providers::HWMON_ROOT));

    let connectors = output::scan(&output::default_drm_root());
    let preferred = Some(cfg.display.connector.as_str()).filter(|s| !s.is_empty());
    let titan = output::find_titan(&connectors, preferred)?;
    app::run(&cfg, titan)
}

fn setup_output(connector: &str, mode: &str, apply: bool) -> Result<()> {
    let connectors = output::scan(&output::default_drm_root());
    let titan = output::find_titan(&connectors, Some(connector))?;
    let layout = output::gnome::capture()?;

    // Cross-check: every connector enabled in DRM must show up in the gdctl
    // capture. If any is missing the capture is incomplete and applying the
    // configuration would turn off the user's monitors.
    for drm in &connectors {
        if drm.enabled && !layout.current_modes.iter().any(|(c, _)| *c == drm.name) {
            return Err(error::AppError::Gnome(format!(
                "connector `{}` is enabled in DRM but does not appear in `gdctl show`; incomplete capture",
                drm.name
            )));
        }
    }

    // The mode must come from the list exposed by gdctl, not from sysfs.
    let mode = layout.mode_for(&titan.name, mode);
    let args = output::gnome::build_enable_args(&layout, &titan.name, &mode)?;

    println!("Command to be executed:");
    println!("  gdctl {}", args.join(" "));
    println!();

    let result = output::gnome::run_enable(&args, apply)?;
    println!("{result}");
    if !apply {
        println!(
            "Review the configuration and run again with: titan-lcd output setup --connector {} --apply",
            titan.name
        );
    }
    Ok(())
}
