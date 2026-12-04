pub mod clock;
pub mod hwmon;
pub mod nvidia;
pub mod system;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::config::{Config, MetricCfg, MetricKind};
use crate::model::{AppEvent, MetricSample};

pub const HWMON_ROOT: &str = "/sys/class/hwmon";

const CLOCK_INTERVAL: Duration = Duration::from_secs(1);
const SENSOR_INTERVAL: Duration = Duration::from_secs(2);

/// Set of data provider threads and their event channel.
pub struct Manager {
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
    rx: Option<Receiver<AppEvent>>,
}

impl Manager {
    pub fn start(cfg: &Config) -> Self {
        Self::start_with_hwmon_root(cfg, PathBuf::from(HWMON_ROOT))
    }

    pub fn start_with_hwmon_root(cfg: &Config, hwmon_root: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let handles = vec![
            spawn_clock(cfg, &tx, &stop),
            spawn_hwmon(cfg, hwmon_root, &tx, &stop),
            spawn_nvidia(cfg, &tx, &stop),
        ];

        Self {
            stop,
            handles,
            rx: Some(rx),
        }
    }

    /// Takes the event receiver so the UI thread can consume it.
    pub fn take_receiver(&mut self) -> Option<Receiver<AppEvent>> {
        self.rx.take()
    }

    /// Stops the providers and waits for them to finish.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_clock(cfg: &Config, tx: &Sender<AppEvent>, stop: &Arc<AtomicBool>) -> JoinHandle<()> {
    let tx = tx.clone();
    let stop = stop.clone();
    let format = clock::ClockFormat::parse(&cfg.clock.format);
    spawn_interval(stop, CLOCK_INTERVAL, move || {
        let state = clock::now(format);
        let _ = tx.send(AppEvent::Clock(state));
    })
}

fn spawn_hwmon(
    cfg: &Config,
    hwmon_root: PathBuf,
    tx: &Sender<AppEvent>,
    stop: &Arc<AtomicBool>,
) -> JoinHandle<()> {
    let metrics: Vec<MetricCfg> = cfg
        .metrics
        .iter()
        .filter(|m| m.kind == MetricKind::Hwmon)
        .cloned()
        .collect();
    let tx = tx.clone();
    let stop = stop.clone();
    spawn_interval(stop, SENSOR_INTERVAL, move || {
        for metric in &metrics {
            let selector = match metric.hwmon_selector() {
                Ok(selector) => selector,
                Err(_) => continue,
            };
            let sample = match hwmon::read_selected(&hwmon_root, &selector) {
                Ok(value_c) => MetricSample::new(metric.id.clone(), format!("{value_c:.0}°C"), ""),
                Err(err) => MetricSample::new(metric.id.clone(), "—", err.to_string()),
            };
            let _ = tx.send(AppEvent::Metric(sample));
        }
    })
}

fn spawn_nvidia(cfg: &Config, tx: &Sender<AppEvent>, stop: &Arc<AtomicBool>) -> JoinHandle<()> {
    let metrics: Vec<MetricCfg> = cfg
        .metrics
        .iter()
        .filter(|m| m.kind == MetricKind::Nvidia)
        .cloned()
        .collect();
    if metrics.is_empty() {
        return spawn_interval(stop.clone(), SENSOR_INTERVAL, || {});
    }
    // NVML is opened once and reused for every reading.
    let mut provider = nvidia::NvidiaProvider::new();
    let tx = tx.clone();
    let stop = stop.clone();
    spawn_interval(stop, SENSOR_INTERVAL, move || {
        let sample = match provider.read() {
            Ok(reading) => MetricSample::new(
                "gpu-reading",
                format!("{:.0}°C", reading.temp_c),
                reading.detail(),
            ),
            Err(err) => MetricSample::new("gpu-reading", "—", err.to_string()),
        };
        for metric in &metrics {
            let _ = tx.send(AppEvent::Metric(MetricSample {
                id: metric.id.clone(),
                ..sample.clone()
            }));
        }
    })
}

fn spawn_interval<F>(stop: Arc<AtomicBool>, interval: Duration, mut work: F) -> JoinHandle<()>
where
    F: FnMut() + Send + 'static,
{
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            work();
            let deadline = Instant::now() + interval;
            while Instant::now() < deadline {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn manager_emits_clock_and_hwmon_events() {
        let cfg = Config::default();
        let mut cfg = cfg.clone();
        cfg.metrics = crate::config::default_metrics(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hwmon"),
        );

        let mut manager = Manager::start_with_hwmon_root(
            &cfg,
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hwmon"),
        );
        let rx = manager.take_receiver().unwrap();

        let mut clock_seen = false;
        let mut cpu_seen = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !(clock_seen && cpu_seen) {
            if let Ok(event) = rx.recv_timeout(Duration::from_millis(500)) {
                match event {
                    AppEvent::Clock(state) => {
                        assert!(!state.time.is_empty());
                        clock_seen = true;
                    }
                    AppEvent::Metric(sample) => {
                        if sample.id == "cpu" {
                            assert!(sample.value.ends_with('C'));
                            cpu_seen = true;
                        }
                    }
                }
            }
        }
        manager.stop();
        assert!(clock_seen, "no clock event received");
        assert!(cpu_seen, "cpu metric not received");
    }
}
