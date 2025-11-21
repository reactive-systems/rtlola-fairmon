use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
    thread,
    time::Duration,
};

use rtlola_io_plugins::{
    inputs::{
        csv_plugin::{CsvEventSource, CsvInputSourceKind, CsvRecord},
        Event, EventFactory, EventSource, MappedFactory,
    },
    rtlola_frontend::RtLolaMir,
    time::AbsoluteFloat,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum DataSourceConfig {
    Csv { path: PathBuf, delay: CsvDelay },
    EuApi {},
    Tcp { address: IpAddr, port: u64 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum CsvDelay {
    None,
    TimeColumn,
    Uniform { duration: u64 },
}

pub(crate) fn load_data(
    input_queue: Sender<Event>,
    source_config: DataSourceConfig,
    ir: &RtLolaMir,
    shutdown_signal: Arc<AtomicBool>,
) {
    match source_config {
        DataSourceConfig::Csv { path, delay } => {
            load_csv(input_queue, path, delay, ir, shutdown_signal)
        }
        DataSourceConfig::EuApi {} => todo!(),
        DataSourceConfig::Tcp { .. } => todo!(),
    }
}

pub(crate) fn load_csv(
    input_queue: Sender<Event>,
    path: PathBuf,
    delay: CsvDelay,
    ir: &RtLolaMir,
    shutdown_signal: Arc<AtomicBool>,
) {
    let mut csv: CsvEventSource<AbsoluteFloat> =
        CsvEventSource::setup(None, CsvInputSourceKind::File(path), ir).unwrap();
    let input_map = ir
        .inputs
        .iter()
        .map(|i| (i.name.clone(), i.reference))
        .collect();
    let factory: MappedFactory<CsvRecord> =
        MappedFactory::new(input_map, csv.init_data().unwrap()).unwrap();
    let mut last_time = Duration::new(0, 0);
    while let Some((event, ts)) = csv.next_event().unwrap() {
        match delay {
            CsvDelay::None => {}
            CsvDelay::TimeColumn => thread::sleep(ts - last_time),
            CsvDelay::Uniform { duration } => thread::sleep(Duration::from_millis(duration)),
        }
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping csv loader");
            return;
        }
        last_time = ts;
        let event = factory.get_event(event).unwrap();
        println!("emmiting event: {event:?}");
        input_queue.send(event).unwrap();
    }
}
