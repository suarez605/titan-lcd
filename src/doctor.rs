//! Environment diagnostics for phases 0 and 1.

use std::process::Command;

use crate::error::Result;
use crate::output::{self, has_native_mode};
use crate::providers::{hwmon, system};

/// Runs the diagnostics. Returns `Err` if something essential is missing.
pub fn run() -> Result<()> {
    println!("titan-lcd doctor");
    println!();

    let mut failures = 0;

    // 1. Graphical session.
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if session == "wayland" {
        ok(&format!("session: Wayland ({desktop})"));
    } else {
        fail(&format!(
            "session: {} (Wayland + GNOME recommended)",
            if session.is_empty() {
                "unknown"
            } else {
                &session
            }
        ));
        failures += 1;
    }

    // 2. gdctl and DRM lease support.
    match Command::new("gdctl").args(["set", "--help"]).output() {
        Ok(out) if out.status.success() => {
            let help = String::from_utf8_lossy(&out.stdout);
            if help.contains("--for-lease-monitor") {
                ok("gdctl: available with DRM lease support");
            } else {
                ok("gdctl: available (DRM lease not exposed)");
            }
        }
        _ => {
            fail("gdctl: not available (is GNOME/Mutter installed?)");
            failures += 1;
        }
    }

    // 3. Titan output.
    let connectors = output::scan(&output::default_drm_root());
    let preferred = None;
    match output::find_titan(&connectors, preferred) {
        Ok(titan) => {
            let product = titan.product.as_deref().unwrap_or("no EDID");
            let state = if titan.enabled {
                "enabled"
            } else {
                "NOT enabled"
            };
            ok(&format!(
                "Titan LCD: {} ({}) mode={} [{}]",
                titan.name,
                product,
                if has_native_mode(titan) {
                    "720x1280 OK"
                } else {
                    "720x1280 missing"
                },
                state
            ));
            if !titan.enabled {
                println!(
                    "       -> run: titan-lcd output setup --connector {} --apply",
                    titan.name
                );
                failures += 1;
            }
            if !has_native_mode(titan) {
                fail("       the EDID does not expose the native 720x1280 mode");
                failures += 1;
            }
        }
        Err(err) => {
            fail(&format!("Titan LCD: {err}"));
            println!("       -> check the DisplayPort cable and `titan-lcd outputs`");
            failures += 1;
        }
    }

    // 4. NVIDIA GPU (informational, non-blocking).
    match nvidia_summary() {
        Some(summary) => ok(&format!("GPU: {summary}")),
        None => println!("[--] GPU: could not query nvidia-smi/NVML"),
    }

    // 5. hwmon sensors.
    let readings = hwmon::discover(std::path::Path::new("/sys/class/hwmon"));
    let cpu = readings
        .iter()
        .find(|r| r.name == "coretemp" && r.label == "Package id 0");
    let nvme_count = readings
        .iter()
        .filter(|r| r.name == "nvme" && r.label == "Composite")
        .count();
    match cpu {
        Some(reading) => ok(&format!("CPU sensor: {:.0}°C", reading.value_c)),
        None => {
            fail("CPU sensor: coretemp/Package id 0 not found");
            failures += 1;
        }
    }
    if nvme_count > 0 {
        ok(&format!("NVMe sensors: {nvme_count} Composite readings"));
    } else {
        println!("[--] NVMe sensors: none detected");
    }

    // 6. System load.
    match system::read(std::path::Path::new("/proc")) {
        Ok(reading) => ok(&format!(
            "system: load {:.2}, used RAM {:.0}%",
            reading.load1, reading.mem_used_pct
        )),
        Err(err) => println!("[--] system: {err}"),
    }

    println!();
    if failures == 0 {
        println!("Ready. Run: titan-lcd run --config config.toml");
        Ok(())
    } else {
        println!("{failures} failed checks");
        Err(crate::error::AppError::Config(format!(
            "{failures} failed checks"
        )))
    }
}

fn nvidia_summary() -> Option<String> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=name,driver_version", "--format=csv,noheader"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&output.stdout);
    let line = line.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return None;
    }
    let mut parts = line.splitn(2, ',');
    let name = parts.next().unwrap_or("").trim();
    let driver = parts.next().unwrap_or("").trim();
    Some(format!("{name} (driver {driver})"))
}

fn ok(text: &str) {
    println!("[OK] {text}");
}

fn fail(text: &str) {
    println!("[!!] {text}");
}

/// Shared helper to list DRM outputs.
pub fn list_outputs() -> Result<()> {
    let connectors = output::scan(&output::default_drm_root());
    if connectors.is_empty() {
        println!("no DRM outputs found in /sys/class/drm");
        return Ok(());
    }
    for connector in connectors {
        let product = connector.product.as_deref().unwrap_or("-");
        println!(
            "{:<10} {:<12} enabled={:<5} product={} modes={}",
            connector.name,
            connector.status,
            connector.enabled,
            product,
            connector.modes.len()
        );
    }
    Ok(())
}

/// Shared helper to list sensors.
pub fn list_sensors() -> Result<()> {
    println!("hwmon (/sys/class/hwmon)");
    for reading in hwmon::discover(std::path::Path::new("/sys/class/hwmon")) {
        let device = reading.device.as_deref().unwrap_or("-");
        println!(
            "  {name:<12} {label:<16} {value:>6.1}°C  device={device}",
            name = reading.name,
            label = reading.label,
            value = reading.value_c
        );
    }

    println!();
    println!("nvidia");
    match nvidia_summary() {
        Some(summary) => println!("  {summary}"),
        None => println!("  not available"),
    }

    println!();
    println!("system (/proc)");
    match system::read(std::path::Path::new("/proc")) {
        Ok(reading) => println!(
            "  load {:.2}  used RAM {:.0}%",
            reading.load1, reading.mem_used_pct
        ),
        Err(err) => println!("  {err}"),
    }
    Ok(())
}
