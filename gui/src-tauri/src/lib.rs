mod data_source;
pub mod monitor;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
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
) -> Result<(), ()> {
    let mir = parse(&ParserConfig::for_string(spec.into())).unwrap();
    let config = VisConfig::parse_tags(&mir);
    app_handle.emit("init_plots", &config).unwrap();

    let signal = state.shutdown_signal.clone();
    thread::spawn(move || {
        let sink = config.sink(app_handle, &mir);
        run_monitor(source_config, mir, &signal, sink);
        println!("stopped loading data");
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
