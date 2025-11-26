use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use humantime::parse_rfc3339;
use rtlola_dsa::{
    analysis::AnalysisType,
    event_source::{DSAError, DSAEventSource},
};
use rtlola_io_plugins::{
    inputs::{
        csv_plugin::{CsvEventSource, CsvInputSourceKind},
        EventSource,
    },
    outputs::{Incremental, VerdictsSink},
    rtlola_frontend::RtLolaMir,
    time::{AbsoluteFloat, AbsoluteRfc, TimeRepresentation},
};
use rtlola_streamir_interpreter::config::builder::ConfigBuilder;
use serde::{Deserialize, Serialize};

use crate::monitor::VisSink;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum DataSourceConfig {
    Csv {
        path: PathBuf,
        delay: CsvDelay,
        time_format: CsvTimeFormat,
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) enum CsvTimeFormat {
    AbsoluteRfc,
    AbsoluteFloat,
}

pub(crate) fn run_monitor(
    source_config: DataSourceConfig,
    ir: RtLolaMir,
    shutdown_signal: &Arc<AtomicBool>,
    sink: VisSink,
) {
    match source_config {
        DataSourceConfig::Csv {
            path,
            delay,
            time_format,
        } => match time_format {
            CsvTimeFormat::AbsoluteFloat => {
                run_csv::<AbsoluteFloat>(path, delay, ir, &shutdown_signal, sink)
            }
            CsvTimeFormat::AbsoluteRfc => {
                run_csv::<AbsoluteRfc>(path, delay, ir, &shutdown_signal, sink)
            }
        },
        DataSourceConfig::EuApi {
            pagesize,
            from,
            to,
            analysis,
            key,
        } => {
            run_api(
                pagesize,
                from,
                to,
                analysis,
                key,
                ir,
                &shutdown_signal,
                sink,
            );
        }
        DataSourceConfig::Tcp { .. } => todo!(),
    }
}

pub(crate) fn run_csv<T: TimeRepresentation>(
    path: PathBuf,
    delay: CsvDelay,
    ir: RtLolaMir,
    shutdown_signal: &Arc<AtomicBool>,
    mut sink: VisSink,
) {
    let mut csv: CsvEventSource<T> =
        CsvEventSource::setup(None, CsvInputSourceKind::File(path), &ir).unwrap();

    let mut monitor = ConfigBuilder::new()
        .with_ir(ir)
        .unwrap()
        .offline::<T>()
        .with_mapped_events()
        .with_verdict::<Incremental>()
        .output_time::<AbsoluteRfc>()
        .optimize_all()
        .unwrap()
        .build()
        .monitor_with_data(csv.init_data().unwrap())
        .unwrap();

    while let Some((event, ts)) = csv.next_event().unwrap() {
        match delay {
            CsvDelay::None => {}
            CsvDelay::TimeColumn => todo!(),
            CsvDelay::Uniform { duration } => thread::sleep(Duration::from_millis(duration)),
        }
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping csv loader");
            return;
        }
        let verdict = monitor.accept_event(event, ts).unwrap();
        sink.sink_verdicts(verdict).unwrap();
    }
}

pub(crate) fn run_api(
    pagesize: usize,
    mut from: String,
    mut to: String,
    analysis: AnalysisSelection,
    key: String,
    ir: RtLolaMir,
    shutdown_signal: &Arc<AtomicBool>,
    mut sink: VisSink,
) {
    from.push_str("T00:00:00Z");
    to.push_str("T00:00:00Z");
    let from = parse_rfc3339(&from).unwrap();
    let to = parse_rfc3339(&to).unwrap();
    let key = Some(key)
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .unwrap_or_else(|| std::env::var("API_KEY").unwrap());

    let mut event_source = DSAEventSource::new(from, to, key, pagesize, analysis.into());

    let mut monitor = ConfigBuilder::new()
        .with_ir(ir)
        .unwrap()
        .offline::<AbsoluteRfc>()
        .output_time::<AbsoluteRfc>()
        .with_mapped_events()
        .with_verdict::<Incremental>()
        .optimize_all()
        .unwrap()
        .build()
        .monitor_with_data(event_source.init_data().unwrap())
        .unwrap();

    let duration = Duration::new(0, 100);

    let mut next_event_counter = 0;
    loop {
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping dsa loader");
            return;
        }
        next_event_counter += 1;
        let event = event_source.next_event();
        match event {
            Ok(Some((event, ts))) => {
                println!("next event counter: {next_event_counter}");
                let verdict = monitor.accept_event(event, ts).unwrap();
                sink.sink_verdicts(verdict).unwrap();
            }
            Ok(None) => {
                break;
            }
            Err(DSAError::TooManyAttempts) => {
                println!("too many attempts: sleeping now");
                thread::sleep(Duration::new(2, 0));
            }
            Err(other) => panic!("{other}"),
        }
        thread::sleep(duration);
    }
}
