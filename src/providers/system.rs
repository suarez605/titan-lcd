use std::fs;

use crate::error::{io_err, Result};

/// System load and memory, read from `/proc` without dependencies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemReading {
    pub load1: f64,
    pub mem_used_pct: f64,
}

/// Reads `/proc/loadavg` and `/proc/meminfo`.
pub fn read(proc_root: &std::path::Path) -> Result<SystemReading> {
    let loadavg = fs::read_to_string(proc_root.join("loadavg"))
        .map_err(|e| io_err(proc_root.join("loadavg"), e))?;
    let load1 = loadavg
        .split_whitespace()
        .next()
        .unwrap_or("0")
        .parse::<f64>()
        .unwrap_or(0.0);

    let meminfo = fs::read_to_string(proc_root.join("meminfo"))
        .map_err(|e| io_err(proc_root.join("meminfo"), e))?;
    let mut total_kb = 0f64;
    let mut available_kb = 0f64;
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available_kb = parse_kb(rest);
        }
    }
    let mem_used_pct = if total_kb > 0.0 {
        ((total_kb - available_kb) / total_kb * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    Ok(SystemReading {
        load1,
        mem_used_pct,
    })
}

fn parse_kb(rest: &str) -> f64 {
    rest.split_whitespace()
        .next()
        .unwrap_or("0")
        .parse()
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    #[test]
    fn reads_load_and_memory() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-proc");
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = fs::File::create(dir.join("loadavg")).unwrap();
        writeln!(f, "0.42 0.30 0.25 1/1000 999").unwrap();
        let mut f = fs::File::create(dir.join("meminfo")).unwrap();
        writeln!(f, "MemTotal:       32000000 kB").unwrap();
        writeln!(f, "MemAvailable:    8000000 kB").unwrap();

        let reading = read(&dir).unwrap();
        assert!((reading.load1 - 0.42).abs() < 0.001);
        assert!((reading.mem_used_pct - 75.0).abs() < 0.01);
    }
}
