use anyhow::anyhow;
use humantime::parse_rfc3339_weak;
use rtlola_dsa::analysis::AnalysisType;
use rtlola_dsa::event_source::{DSAError, DSAEventSource, DSARecord};
use rtlola_io_plugins::outputs::log_printer::LogPrinter;
use rtlola_io_plugins::outputs::{TotalIncremental, log_printer};
use rtlola_io_plugins::rtlola_frontend::{ParserConfig, parse};
use rtlola_io_plugins::time::AbsoluteRfc;
use rtlola_streamir_interpreter::config::builder::ConfigBuilder;
use std::thread;
use std::time::Duration;
use std::{
    fs::File,
    io::{BufWriter, Write, stderr, stdout},
    path::PathBuf,
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use rtlola_io_plugins::{
    inputs::{
        EventSource,
        csv_plugin::{CsvEventSource, CsvRecord},
    },
    outputs::{VerbosityAnnotations, VerdictsSink},
};

#[derive(Parser)]
struct CliArgs {
    /// The path to the RTLola specification
    spec: PathBuf,
    #[clap(short, long, value_enum, default_value_t=Verbosity::Outputs)]
    /// Specify which streams occur in verdict
    verbosity: Verbosity,
    /// Specify the output directory for the generated files
    #[clap(flatten)]
    output: CliOutput,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Input is given as a CSV File
    Csv {
        /// The path to the input data file
        #[clap(short, long)]
        path: PathBuf,
        /// The monitor skips all events before from
        #[clap(long)]
        from: Option<String>,
        /// The monitor skips all events after to (including to)
        #[clap(long)]
        to: Option<String>,
    },
    /// Call the DSA Api
    Api {
        /// Call the Api starting with this timestamp
        #[clap(long, short)]
        from: String,
        /// Call the Api ending this timestamp
        #[clap(long, short)]
        to: String,
        #[clap(long, short)]
        /// Key to the research Api
        key: String,
        /// Size of each return page
        #[arg(long, default_value_t = 100)]
        pagesize: usize,
        /// Types of analysis to execute (can be specified multiple times)
        #[arg(long, num_args = 1.., value_parser = rtlola_dsa::analysis::AnalysisParser, default_values_t = [AnalysisType::Full])]
        analysis: Vec<AnalysisType>,
    },
}

#[derive(Debug, Clone, Args)]
#[command(next_help_heading = "Output")]
struct CliOutput {
    /// Print output to StdOut (default)
    #[arg(long, group = "output")]
    stdout: bool,
    /// Print output to StdErr
    #[arg(long, group = "output")]
    stderr: bool,
    /// Print output to file
    #[arg(long, group = "output")]
    output_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
enum Output {
    Stdout,
    Stderr,
    File { path: PathBuf },
}

impl Output {
    fn try_into_writer(self) -> anyhow::Result<Box<dyn Write>> {
        match self {
            Output::Stdout => Ok(Box::new(stdout())),
            Output::Stderr => Ok(Box::new(stderr())),
            Output::File { path } => {
                let file = File::create(path)?;
                Ok(Box::new(BufWriter::new(file)))
            }
        }
    }
}

impl From<CliOutput> for Output {
    fn from(value: CliOutput) -> Self {
        let CliOutput {
            stdout,
            stderr,
            output_file,
        } = value;
        match (stdout, stderr, output_file) {
            (false, false, None) => Output::Stdout,
            (true, false, None) => Output::Stdout,
            (false, true, None) => Output::Stderr,
            (false, false, Some(path)) => Output::File { path },
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Verbosity {
    Streams,
    Outputs,
    Silent,
    Public,
}

impl From<Verbosity> for log_printer::Verbosity {
    fn from(value: Verbosity) -> Self {
        match value {
            Verbosity::Outputs => log_printer::Verbosity::Outputs,
            Verbosity::Silent => log_printer::Verbosity::Silent,
            Verbosity::Public => log_printer::Verbosity::Public,
            Verbosity::Streams => log_printer::Verbosity::Streams,
        }
    }
}

fn main() -> anyhow::Result<()> {
    let CliArgs {
        spec,
        verbosity,
        output,
        command,
    } = CliArgs::parse();
    let output: Output = output.into();
    match command {
        Commands::Csv { path, from, to } => {
            let from = from
                .map(|ts| {
                    parse_rfc3339_weak(&ts)
                        .map_err(|e| anyhow!("Could not parse from timestamp: {e}"))
                })
                .transpose()?;
            let to = to
                .map(|ts| {
                    parse_rfc3339_weak(&ts)
                        .map_err(|e| anyhow!("Could not parse to timestamp: {e}"))
                })
                .transpose()?;
            let ir = parse(&ParserConfig::from_path(spec)?)?;
            let mut event_source = CsvEventSource::<AbsoluteRfc>::setup(
                None,
                rtlola_io_plugins::inputs::csv_plugin::CsvInputSourceKind::File(path),
                &ir,
            )
            .map_err(|e| anyhow!(e.to_string()))?;

            let annotations = VerbosityAnnotations::new(&ir)?;
            let mut verdict_sink =
                LogPrinter::<AbsoluteRfc, termcolor::Ansi<_>>::new_with_annotations(
                    verbosity.into(),
                    &ir,
                    annotations,
                )
                .map_err(|e| anyhow!(e))?
                .sink(output.try_into_writer()?);

            let mut monitor = ConfigBuilder::new()
                .with_ir(ir)?
                .offline::<AbsoluteRfc>()
                .with_mapped_events::<CsvRecord>()
                .with_verdict::<TotalIncremental>()
                .output_time::<AbsoluteRfc>()
                .build()
                .monitor_with_data(event_source.init_data()?)?;
            while let Some((ev, ts)) = event_source.next_event()? {
                if let Some(from) = &from {
                    if ts.get_ref() < from {
                        continue;
                    }
                }
                if let Some(to) = &to {
                    if ts.get_ref() >= to {
                        break;
                    }
                }
                let v = monitor.accept_event(ev, ts)?;
                verdict_sink.sink_verdicts(v)?;
            }
            Ok(())
        }
        Commands::Api {
            from,
            to,
            key,
            pagesize,
            analysis,
        } => {
            let from = parse_rfc3339_weak(&from)
                .map_err(|e| anyhow!("Could not parse from timestamp: {e}"))?;

            let to = parse_rfc3339_weak(&to)
                .map_err(|e| anyhow!("Could not parse to timestamp: {e}"))?;
            let mut event_source = DSAEventSource::new(from, to, key, pagesize, analysis);

            let ir = parse(&ParserConfig::from_path(spec)?)?;

            let annotations = VerbosityAnnotations::new(&ir)?;
            let mut verdict_sink =
                LogPrinter::<AbsoluteRfc, termcolor::Ansi<_>>::new_with_annotations(
                    verbosity.into(),
                    &ir,
                    annotations,
                )
                .map_err(|e| anyhow!(e))?
                .sink(output.try_into_writer()?);

            let mut monitor = ConfigBuilder::new()
                .with_ir(ir)?
                .offline::<AbsoluteRfc>()
                .with_mapped_events::<DSARecord>()
                .with_verdict::<TotalIncremental>()
                .output_time::<AbsoluteRfc>()
                .optimize_all()?
                .build()
                .monitor()?;
            loop {
                let event = event_source.next_event();
                match event {
                    Ok(Some((event, ts))) => {
                        let verdict = monitor.accept_event(event, ts).unwrap();
                        verdict_sink.sink_verdicts(verdict).unwrap();
                    }
                    Ok(None) => {
                        break;
                    }
                    Err(DSAError::TooManyAttempts) => {
                        thread::sleep(Duration::new(2, 0));
                    }
                    Err(other) => panic!("{other}"),
                }
            }
            Ok(())
        }
    }
}
