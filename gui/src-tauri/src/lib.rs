mod data_source;
pub mod monitor;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use dotenv::dotenv;
use rtlola_io_plugins::rtlola_frontend::{parse, ParserConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    data_source::{run_monitor, DataSourceConfig},
    monitor::VisConfig,
};

#[derive(Serialize, Deserialize)]
struct AppData {
    shutdown_signal: Arc<AtomicBool>,
}

impl AppData {
    fn new() -> Self {
        Self {
            shutdown_signal: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[tauri::command]
async fn dom_loaded(_app_handle: AppHandle) {}

#[tauri::command]
async fn run_monitor_cmd(
    app_handle: AppHandle,
    state: State<'_, AppData>,
    spec: String,
    source_config: DataSourceConfig,
) -> Result<(), (&'static str, String)> {
    let mir = parse(&ParserConfig::for_string(spec.into()))
        .map_err(|e| ("Error parsing specification".into(), e.to_string()))?;
    let config =
        VisConfig::parse_tags(&mir).map_err(|msg| ("Error parsing visualization tags", msg))?;

    if config.plots.is_empty() {
        return Err((
            "No plots configured",
            "configure at least one stream in the specification for visualization".into(),
        ));
    }

    app_handle.emit("init_plots", &config).unwrap();
    thread::sleep(Duration::from_millis(100));

    let signal = state.shutdown_signal.clone();
    thread::spawn(move || {
        let sink = config.sink(app_handle.clone(), &mir);
        if let Err(e) = run_monitor(source_config, mir, &signal, sink) {
            app_handle.emit("show-error", e).unwrap();
        }
        app_handle.emit("monitor-stopped", ()).unwrap();
        signal.store(false, Ordering::Relaxed);
    });

    Ok(())
}

#[tauri::command]
async fn stop_monitor_cmd(state: State<'_, AppData>) -> Result<(), ()> {
    state.shutdown_signal.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    dotenv().ok();
    tauri::Builder::default()
        .setup(|app| {
            let state = AppData::new();
            app.manage(state);
            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            dom_loaded,
            run_monitor_cmd,
            stop_monitor_cmd
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
