use std::process::Command;

use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;

use crate::error::{AppError, Result};

/// Aggregated NVIDIA GPU reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NvidiaReading {
    pub temp_c: f64,
    pub utilization_pct: f64,
    pub power_w: f64,
}

impl NvidiaReading {
    pub fn detail(&self) -> String {
        format!("{:.0}% · {:.0} W", self.utilization_pct, self.power_w)
    }
}

/// NVIDIA reading provider. Keeps NVML open between readings.
pub struct NvidiaProvider {
    nvml: Option<Nvml>,
}

impl Default for NvidiaProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl NvidiaProvider {
    pub fn new() -> Self {
        let nvml = Nvml::init().ok();
        Self { nvml }
    }

    pub fn read(&mut self) -> Result<NvidiaReading> {
        if let Some(nvml) = &self.nvml {
            match read_nvml(nvml) {
                Ok(reading) => return Ok(reading),
                Err(err) => {
                    // NVML can fail after suspend/resume; fall back to nvidia-smi.
                    if let Ok(reading) = read_nvidia_smi() {
                        return Ok(reading);
                    }
                    return Err(err);
                }
            }
        }
        read_nvidia_smi()
    }
}

fn read_nvml(nvml: &Nvml) -> Result<NvidiaReading> {
    let device = nvml
        .device_by_index(0)
        .map_err(|e| AppError::Ui(format!("NVML device 0: {e}")))?;
    let temp_c = device
        .temperature(TemperatureSensor::Gpu)
        .map_err(|e| AppError::Ui(format!("NVML temperature: {e}")))? as f64;
    let utilization_pct = device
        .utilization_rates()
        .map_err(|e| AppError::Ui(format!("NVML utilization: {e}")))?
        .gpu as f64;
    let power_w = device
        .power_usage()
        .map_err(|e| AppError::Ui(format!("NVML power_usage: {e}")))? as f64
        / 1000.0;
    Ok(NvidiaReading {
        temp_c,
        utilization_pct,
        power_w,
    })
}

fn read_nvidia_smi() -> Result<NvidiaReading> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=temperature.gpu,utilization.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .map_err(|e| AppError::Ui(format!("nvidia-smi: {e}")))?;
    if !output.status.success() {
        return Err(AppError::Ui(format!(
            "nvidia-smi exited with {}",
            output.status
        )));
    }
    let line = String::from_utf8_lossy(&output.stdout);
    let line = line.lines().next().unwrap_or("").trim();
    let mut parts = line.split(',').map(|p| p.trim());
    let temp_c = parse_num(parts.next())?;
    let utilization_pct = parse_num(parts.next())?;
    let power_w = parse_num(parts.next())?;
    Ok(NvidiaReading {
        temp_c,
        utilization_pct,
        power_w,
    })
}

fn parse_num(token: Option<&str>) -> Result<f64> {
    let token = token.unwrap_or("");
    let token = token.trim_end_matches("W").trim_end_matches("%").trim();
    token
        .parse::<f64>()
        .map_err(|_| AppError::Ui(format!("nvidia-smi returned `{token}`")))
}
