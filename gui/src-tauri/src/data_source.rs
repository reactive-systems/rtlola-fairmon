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

use humantime::parse_rfc3339;
use rtlola_dsa::{analysis::AnalysisType, event_source::DSAEventSource};
use rtlola_io_plugins::{
    inputs::{
        csv_plugin::{CsvEventSource, CsvInputSourceKind, CsvRecord},
        AssociatedEventFactory, Event, EventFactory, EventSource, MappedFactory,
    },
    rtlola_frontend::RtLolaMir,
    time::AbsoluteFloat,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum DataSourceConfig {
    Csv {
        path: PathBuf,
        delay: CsvDelay,
    },
    EuApi {
        pagesize: usize,
        from: String,
        to: String,
        analysis: AnalysisSelection,
        key: String,
    },
    Tcp {
        address: IpAddr,
        port: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AnalysisSelection {
    full: bool,
    decision: bool,
    languages: Vec<String>,
}

impl From<AnalysisSelection> for Vec<AnalysisType> {
    fn from(value: AnalysisSelection) -> Self {
        [
            value.full.then_some(AnalysisType::Full),
            value.decision.then_some(AnalysisType::Decision),
            (!value.languages.is_empty()).then_some(AnalysisType::Language(value.languages)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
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
        DataSourceConfig::EuApi {
            pagesize,
            from,
            to,
            analysis,
            key,
        } => {
            load_api(
                pagesize,
                from,
                to,
                analysis,
                key,
                shutdown_signal,
                input_queue,
                ir,
            );
        }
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

pub(crate) fn load_api(
    pagesize: usize,
    mut from: String,
    mut to: String,
    analysis: AnalysisSelection,
    key: String,
    shutdown_signal: Arc<AtomicBool>,
    input_queue: Sender<Event>,
    ir: &RtLolaMir,
) {
    from.push_str("T00:00:00Z");
    to.push_str("T00:00:00Z");
    let from = parse_rfc3339(&from).unwrap();
    let to = parse_rfc3339(&to).unwrap();
    let mut event_source = DSAEventSource::new(from, to, key, pagesize, analysis.into());
    let input_map = ir
        .inputs
        .iter()
        .map(|i| (i.name.clone(), i.reference))
        .collect();
    let factory =
        <<DSAEventSource as EventSource<_>>::Record as AssociatedEventFactory>::Factory::new(
            input_map,
            (),
        )
        .unwrap();

    let duration = Duration::new(0, 100);

    while let Some((event, ts)) = event_source.next_event().unwrap() {
        thread::sleep(duration);
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping dsa loader");
            return;
        }
        let event = factory.get_event(event).unwrap();
        println!("emmiting event: {event:?}");
        input_queue.send(event).unwrap();
    }
}
