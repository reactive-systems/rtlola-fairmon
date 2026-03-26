use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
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
    time::{AbsoluteFloat, AbsoluteRfc, OutputTimeRepresentation, TimeRepresentation},
};
use rtlola_streamir_interpreter::config::builder::ConfigBuilder;
use serde::{Deserialize, Serialize};

use crate::monitor::{DisplayTime, VisSink};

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
) -> Result<(), (&'static str, String)> {
    match source_config {
        DataSourceConfig::Csv {
            path,
            delay,
            time_format,
        } => match time_format {
            CsvTimeFormat::AbsoluteFloat => run_csv(path, delay, ir, &shutdown_signal, sink),
            CsvTimeFormat::AbsoluteRfc => run_csv(
                path,
                delay,
                ir,
                &shutdown_signal,
                sink.set_time::<AbsoluteRfc>(),
            ),
        },
        DataSourceConfig::EuApi {
            pagesize,
            from,
            to,
            analysis,
            key,
        } => run_api(
            pagesize,
            from,
            to,
            analysis,
            key,
            ir,
            &shutdown_signal,
            sink.set_time::<AbsoluteRfc>(),
        ),
        DataSourceConfig::Tcp { .. } => todo!(),
    }
}

pub(crate) fn run_csv<T: OutputTimeRepresentation + DisplayTime>(
    path: PathBuf,
    delay: CsvDelay,
    ir: RtLolaMir,
    shutdown_signal: &Arc<AtomicBool>,
    mut sink: VisSink<T>,
) -> Result<(), (&'static str, String)> {
    let mut csv: CsvEventSource<T> =
        CsvEventSource::setup(None, CsvInputSourceKind::File(path), &ir)
            .map_err(|e| ("Error loading csv trace", e.to_string()))?;

    let mut monitor = ConfigBuilder::new()
        .with_ir(ir)
        .unwrap()
        .offline::<T>()
        .with_mapped_events()
        .with_verdict::<Incremental>()
        .output_time::<T>()
        .optimize_all()
        .unwrap()
        .build()
        .monitor_with_data(
            csv.init_data()
                .map_err(|e| ("Error initializing csv source", e.to_string()))?,
        )
        .map_err(|e| ("Error initializing monitor", e.to_string()))?;

    let mut last_update = Duration::new(0, 0);
    let mut t = T::default();
    while let Some((event, ts)) = csv
        .next_event()
        .map_err(|e| ("Error loading CSV event", e.to_string()))?
    {
        match delay {
            CsvDelay::None => {}
            CsvDelay::TimeColumn => {
                let ts_d = t.convert_from(ts.clone());
                thread::sleep(ts_d.saturating_sub(last_update));
                last_update = ts_d;
            }
            CsvDelay::Uniform { duration } => thread::sleep(Duration::from_millis(duration)),
        }
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping csv loader");
            break;
        }
        let verdict = monitor
            .accept_event(event, ts)
            .map_err(|e| ("Error sending event to monitor", e.to_string()))?;
        sink.sink_verdicts(verdict).unwrap();
    }
    Ok(())
}

pub(crate) fn run_api(
    pagesize: usize,
    mut from: String,
    mut to: String,
    analysis: AnalysisSelection,
    key: String,
    ir: RtLolaMir,
    shutdown_signal: &Arc<AtomicBool>,
    mut sink: VisSink<AbsoluteRfc>,
) -> Result<(), (&'static str, String)> {
    from.push_str("T00:00:00Z");
    to.push_str("T00:00:00Z");
    let from = parse_rfc3339(&from).map_err(|e| {
        (
            "Error initializing DSA loader",
            format!("Parsing from timestamp: {e}"),
        )
    })?;
    let to = parse_rfc3339(&to).map_err(|e| {
        (
            "Error initializing DSA loader",
            format!("Parsing to timestamp: {e}"),
        )
    })?;
    let key = Some(key)
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .map(Ok)
        .unwrap_or_else(|| {
            std::env::var("API_KEY").map_err(|_| {
                (
                    "Error initializing DSA loader",
                    "api key not found in environment".to_string(),
                )
            })
        })?;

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
        .map_err(|e| ("Error initializing monitor", e.to_string()))?;

    let duration = Duration::new(0, 100);

    loop {
        if shutdown_signal.load(Ordering::Relaxed) {
            println!("Stopping dsa loader");
            break;
        }
        let event = event_source.next_event();
        match event {
            Ok(Some((event, ts))) => {
                let verdict = monitor
                    .accept_event(event, ts)
                    .map_err(|e| ("Error sending event to monitor", e.to_string()))?;
                sink.sink_verdicts(verdict).unwrap();
            }
            Ok(None) => {
                break;
            }
            Err(DSAError::TooManyAttempts) => {
                println!("too many attempts: sleeping now");
                thread::sleep(Duration::new(2, 0));
            }
            Err(other) => return Err(("Error querying DSA data", other.to_string())),
        }
        thread::sleep(duration);
    }
    Ok(())
}
