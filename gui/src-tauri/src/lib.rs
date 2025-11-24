mod data_source;
pub mod monitor;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
        Arc,
    },
    thread,
};

use dotenv::dotenv;
use rtlola_io_plugins::rtlola_frontend::{parse, ParserConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    data_source::{load_data, DataSourceConfig},
    monitor::{run_monitor, VisConfig},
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
    let (sender, input_queue) = channel();

    let monitor_mir = mir.clone();
    thread::spawn(|| {
        run_monitor(monitor_mir, config, input_queue, app_handle);
        println!("stopped monitor");
    });

    let signal = state.shutdown_signal.clone();
    thread::spawn(move || {
        load_data(sender, source_config, &mir, signal);
        println!("stopped loading data");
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
