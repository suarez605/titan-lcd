use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};

use crate::config::Config;
use crate::error::{AppError, Result};
use crate::model::{AppEvent, DrmConnector};
use crate::output::{fullscreen, require_enabled};
use crate::providers::Manager;

slint::include_modules!();

/// Consecutive re-placement attempts before giving up.
const MAX_FULLSCREEN_RETRIES: u32 = 20;
/// Fullscreen guardian polling interval.
const GUARD_INTERVAL: Duration = Duration::from_millis(500);

/// Result of the fullscreen guardian check.
enum Placement {
    /// The window is fullscreen on the right output.
    Correct,
    /// Fullscreen on the right output has been requested again.
    Retrying,
    /// Retries are exhausted.
    Failed(String),
}

/// Starts the dashboard on the given output.
///
/// The window opens fullscreen on `titan.name`; if the compositor does not
/// expose that output, startup aborts without touching the other monitors.
pub fn run(cfg: &Config, titan: &DrmConnector) -> Result<()> {
    require_enabled(titan)?;

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .select()
        .map_err(|e| AppError::Ui(e.to_string()))?;

    let ui = AppWindow::new().map_err(|e| AppError::Ui(e.to_string()))?;
    ui.set_rotation(i32::from(cfg.display.rotation));
    ui.set_landscape(cfg.display.rotation == 90 || cfg.display.rotation == 270);
    ui.set_clock_text("--:--:--".into());
    ui.set_date_text(String::new().into());
    // Without configured sensors there is nothing to synchronize.
    if cfg.metrics.is_empty() {
        ui.set_status_text(String::new().into());
    } else {
        ui.set_status_text("syncing sensors…".into());
    }

    let metrics_model = Rc::new(VecModel::<MetricModel>::default());
    for metric in &cfg.metrics {
        metrics_model.push(MetricModel {
            title: metric.title.clone().into(),
            value: "—".into(),
            detail: String::new().into(),
        });
    }
    ui.set_metrics(ModelRc::from(metrics_model.clone()));

    let mut manager = Manager::start(cfg);
    let rx = manager
        .take_receiver()
        .expect("the Manager always exposes a receiver");

    let ids: Vec<String> = cfg.metrics.iter().map(|m| m.id.clone()).collect();
    let weak = ui.as_weak();
    let dispatcher = thread::spawn(move || {
        let mut pending: std::collections::HashSet<String> = ids.iter().cloned().collect();
        while let Ok(event) = rx.recv() {
            match event {
                AppEvent::Clock(state) => {
                    let weak = weak.clone();
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_clock_text(state.time.into());
                        ui.set_date_text(state.date.into());
                    });
                }
                AppEvent::Metric(sample) => {
                    let Some(index) = ids.iter().position(|id| *id == sample.id) else {
                        continue;
                    };
                    pending.remove(&sample.id);
                    let all_ready = pending.is_empty();
                    let weak = weak.clone();
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        let metrics = ui.get_metrics();
                        let Some(model) = metrics.as_any().downcast_ref::<VecModel<MetricModel>>()
                        else {
                            return;
                        };
                        if index < model.row_count() {
                            if let Some(mut row) = model.row_data(index) {
                                row.value = sample.value.into();
                                row.detail = sample.detail.into();
                                model.set_row_data(index, row);
                            }
                        }
                        if all_ready {
                            ui.set_status_text(String::new().into());
                        }
                    });
                }
            }
        }
    });

    let startup_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let error_slot = startup_error.clone();
    let connector = titan.name.clone();
    let weak = ui.as_weak();
    // Immediate request: if the window is already mapped this resolves at once.
    slint::spawn_local(async move {
        let Some(app) = weak.upgrade() else {
            return;
        };
        match app.window().winit_window().await {
            Ok(window) => {
                if let Err(err) = fullscreen::fullscreen_on(&window, &connector) {
                    report_startup_error(&app, &error_slot, err.to_string());
                } else {
                    app.set_status_text(String::new().into());
                }
            }
            Err(err) => {
                report_startup_error(
                    &app,
                    &error_slot,
                    format!("failed to create the window: {err}"),
                );
            }
        }
    })
    .map_err(|e| AppError::Ui(e.to_string()))?;

    // Guardian: on Wayland `set_fullscreen` can be issued before the window is
    // mapped, and Mutter then places it on the active output. The timer checks
    // the real output and repeats the request when needed.
    let _guardian =
        spawn_placement_guardian(ui.as_weak(), titan.name.clone(), startup_error.clone());

    let run_result = ui.run().map_err(|e| AppError::Ui(e.to_string()));

    manager.stop();
    drop(ui);
    let _ = dispatcher.join();

    if let Some(message) = startup_error
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
    {
        return Err(AppError::Ui(message));
    }
    run_result
}

fn spawn_placement_guardian(
    weak: slint::Weak<AppWindow>,
    connector: String,
    error_slot: Arc<Mutex<Option<String>>>,
) -> Timer {
    let attempts = Rc::new(Cell::new(0u32));
    let ever_correct = Rc::new(Cell::new(false));
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, GUARD_INTERVAL, move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let attempts = attempts.clone();
        let ever_correct = ever_correct.clone();
        let connector = connector.clone();
        let placement = app
            .window()
            .with_winit_window(|window| {
                if fullscreen::is_fullscreen_on(window, &connector) {
                    attempts.set(0);
                    ever_correct.set(true);
                    return Placement::Correct;
                }
                attempts.set(attempts.get() + 1);
                if attempts.get() > MAX_FULLSCREEN_RETRIES {
                    let message = format!(
                        "could not place the window on {connector} after {} attempts",
                        MAX_FULLSCREEN_RETRIES
                    );
                    return Placement::Failed(message);
                }
                match fullscreen::fullscreen_on(window, &connector) {
                    Ok(()) => Placement::Retrying,
                    Err(err) => Placement::Failed(err.to_string()),
                }
            })
            .unwrap_or(Placement::Retrying);

        match placement {
            Placement::Correct => {
                if ever_correct.get() {
                    app.set_status_text(String::new().into());
                }
            }
            Placement::Retrying => {
                if ever_correct.get() {
                    app.set_status_text("re-placing the window…".into());
                }
            }
            Placement::Failed(message) => {
                report_startup_error(&app, &error_slot, message);
            }
        }
    });
    timer
}

fn report_startup_error(app: &AppWindow, error_slot: &Mutex<Option<String>>, message: String) {
    eprintln!("error: {message}");
    app.set_status_text(message.clone().into());
    *error_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(message);
    // Short pause so the message is readable if the window briefly shows up
    // on another screen.
    Timer::single_shot(Duration::from_millis(800), || {
        let _ = slint::quit_event_loop();
    });
}
