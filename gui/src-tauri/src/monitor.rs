use std::sync::mpsc::Receiver;
use std::{collections::HashMap, convert::Infallible, thread};

use itertools::Either;
use itertools::Itertools;
use rtlola_interpreter_macros::ValueFactory;
use rtlola_io_plugins::inputs::Event;
use rtlola_io_plugins::rtlola_frontend::mir::OutputReference;
use rtlola_io_plugins::rtlola_frontend::RtLolaMir;
use rtlola_io_plugins::value::Value;
use rtlola_io_plugins::{
    outputs::{factory::VerdictFactory, Change, Incremental, VerdictsSink},
    time::{RelativeFloat, TimeRepresentation},
};
use serde::Deserialize;
use serde::Serialize;
use tauri::AppHandle;
use tauri::Emitter;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisConfig {
    plots: Vec<PlotConfig<PlotMode>>,
}

impl VisConfig {
    pub fn new() -> Self {
        Self { plots: Vec::new() }
    }

    pub fn add_plot(mut self, plot: impl Into<PlotConfig<PlotMode>>) -> Self {
        self.plots.push(plot.into());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotConfig<M> {
    mode: M,
    height: f64,
    name: String,
    retention_strategy: RetentionStrategy,
}

impl PlotConfig<ParameterizedPlotConfig> {
    pub fn new_parameterized(name: &str, source: OutputReference) -> Self {
        Self::new(name, ParameterizedPlotConfig { source })
    }
}

impl From<PlotConfig<UnparameterizedPlotConfig>> for PlotConfig<PlotMode> {
    fn from(value: PlotConfig<UnparameterizedPlotConfig>) -> Self {
        Self {
            mode: PlotMode::Unparameterized(value.mode),
            height: value.height,
            name: value.name,
            retention_strategy: value.retention_strategy,
        }
    }
}

impl PlotConfig<UnparameterizedPlotConfig> {
    pub fn new_unparameterized(name: &str) -> Self {
        Self::new(name, UnparameterizedPlotConfig { lines: Vec::new() })
    }

    pub fn add_line(mut self, name: &str, source: OutputReference) -> Self {
        self.mode.lines.push(UnparameterizedLineConfig {
            name: name.into(),
            source,
        });
        self
    }
}

impl From<PlotConfig<ParameterizedPlotConfig>> for PlotConfig<PlotMode> {
    fn from(value: PlotConfig<ParameterizedPlotConfig>) -> Self {
        Self {
            mode: PlotMode::Parameterized(value.mode),
            height: value.height,
            name: value.name,
            retention_strategy: value.retention_strategy,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum PlotMode {
    Unparameterized(UnparameterizedPlotConfig),
    Parameterized(ParameterizedPlotConfig),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnparameterizedPlotConfig {
    lines: Vec<UnparameterizedLineConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterizedPlotConfig {
    source: OutputReference,
}

#[derive(Clone, Debug, Copy, Serialize, Deserialize)]
#[serde(tag = "type")]
enum RetentionStrategy {
    None,
    Values { values: usize },
    Duration { duration: f64 },
}

impl<M> PlotConfig<M> {
    fn new(name: &str, mode: M) -> Self {
        Self {
            mode,
            height: 300.0,
            name: name.into(),
            retention_strategy: RetentionStrategy::None,
        }
    }
    pub fn set_height(mut self, height: f64) -> Self {
        self.height = height;
        self
    }

    pub fn retain_values(mut self, values: usize) -> Self {
        self.retention_strategy = RetentionStrategy::Values { values };
        self
    }

    pub fn retain_duration(mut self, duration: f64) -> Self {
        self.retention_strategy = RetentionStrategy::Duration { duration };
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UnparameterizedLineConfig {
    name: String,
    source: OutputReference,
}

impl VisConfig {
    pub fn sink(self, handle: AppHandle) -> VisSink {
        let (unparam_line_indices, param_plot_indices): (Vec<_>, _) = self
            .plots
            .iter()
            .enumerate()
            .partition_map(|(plot_id, plot)| match &plot.mode {
                PlotMode::Unparameterized(unparameterized_plot_config) => {
                    Either::Left(unparameterized_plot_config.lines.iter().enumerate().map(
                        move |(line_id, line)| {
                            assert!(matches!(line.source, OutputReference::Unparameterized(_)));
                            (line.source.unparameterized_idx(), (plot_id, line_id))
                        },
                    ))
                }
                PlotMode::Parameterized(parameterized_plot_config) => {
                    assert!(matches!(
                        parameterized_plot_config.source,
                        OutputReference::Parameterized(_)
                    ));
                    Either::Right((
                        parameterized_plot_config.source.parameterized_idx(),
                        plot_id,
                    ))
                }
            });

        let unparam_line_indices = unparam_line_indices.into_iter().flatten().collect();

        let factory = VisFactory {
            unparam_line_indices,
            param_plot_indices,
        };

        VisSink { factory, handle }
    }

    pub fn parse_tags(mir: &RtLolaMir) -> VisConfig {
        let mut plots: HashMap<&String, PlotConfig<PlotMode>> = HashMap::new();
        for output in mir.outputs() {
            if let Some(plot) = output.tags.get("plot") {
                let plot_name = plot.as_ref().unwrap_or(&output.name);

                match output.reference {
                    OutputReference::Unparameterized(_) => {
                        if !plots.contains_key(&plot_name) {
                            plots.insert(
                                plot_name,
                                PlotConfig::new(
                                    plot_name,
                                    PlotMode::Unparameterized(UnparameterizedPlotConfig {
                                        lines: Vec::new(),
                                    }),
                                ),
                            );
                        }

                        let plot = plots.get_mut(&plot_name).unwrap();
                        match &mut plot.mode {
                            PlotMode::Unparameterized(plot) => {
                                plot.lines.push(UnparameterizedLineConfig {
                                    name: output.name.clone(),
                                    source: output.reference,
                                })
                            }
                            PlotMode::Parameterized(_) => panic!(
                                "Attempted to mix unparameterized and parameterized in the same plot"
                            ),
                        }
                    }
                    OutputReference::Parameterized(_) => {
                        if plots.contains_key(&plot_name) {
                            panic!("duplicated parameterized plot");
                        }
                        plots.insert(
                            plot_name,
                            PlotConfig::new(
                                plot_name,
                                PlotMode::Parameterized(ParameterizedPlotConfig {
                                    source: output.reference,
                                }),
                            ),
                        );
                    }
                }

                let plot = plots.get_mut(&plot_name).unwrap();

                if let Some(height) = output.tags.get("height") {
                    let height = height.as_ref().expect("height has to have value");
                    let height: f64 = height.parse().expect("height should be float");
                    plot.height = height;
                }

                if let Some(retain_values) = output.tags.get("retain_values") {
                    let retain_values = retain_values
                        .as_ref()
                        .expect("retain_values has to have value");
                    let retain_values: usize = retain_values
                        .parse()
                        .expect("retain_values should be unsigned int");
                    plot.retention_strategy = RetentionStrategy::Values {
                        values: retain_values,
                    };
                }

                if let Some(retain_duration) = output.tags.get("retain_duration") {
                    let retain_duration = retain_duration
                        .as_ref()
                        .expect("retain_duration has to have value");
                    let retain_duration: f64 = retain_duration
                        .parse()
                        .expect("retain_duration should be unsigned int");
                    plot.retention_strategy = RetentionStrategy::Duration {
                        duration: retain_duration,
                    };
                }
            }
        }

        VisConfig {
            plots: plots.into_values().collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VisFactory {
    unparam_line_indices: HashMap<usize, (usize, usize)>,
    param_plot_indices: HashMap<usize, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisRecord {
    ts: f64,
    updates: Vec<PlotUpdate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
enum PlotUpdate {
    UnparamValue {
        plot_id: usize,
        line_id: usize,
        value: f64,
    },
    ParamValue {
        plot_id: usize,
        param: Vec<Value>,
        param_str: String,
        value: f64,
    },
}

fn parse_float(v: Value) -> f64 {
    match v {
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        Value::Unsigned(i) => i as f64,
        Value::Signed(i) => i as f64,
        Value::Float(f) => f.into_inner(),
        Value::Tuple(_) => unimplemented!(),
        Value::Str(_) | Value::Bytes(_) | Value::Decimal(_) => {
            panic!("not supported")
        }
        Value::None => unreachable!(),
    }
}

impl VerdictFactory<Incremental, RelativeFloat> for VisFactory {
    type Record = VisRecord;

    type Error = Infallible;

    fn get_verdict(
        &mut self,
        rec: Incremental,
        ts: <RelativeFloat as TimeRepresentation>::InnerTime,
    ) -> Result<Self::Record, Self::Error> {
        let ts = ts.as_secs_f64();
        let updates = rec
            .0
            .into_iter()
            .flat_map(|(sr, changes)| match sr {
                OutputReference::Unparameterized(idx) => {
                    let Some(&(plot_id, line_id)) = self.unparam_line_indices.get(&idx) else {
                        return vec![];
                    };
                    let Some(v) = changes.into_iter().find_map(|change| match change {
                        Change::Value(values, value) => {
                            assert!(values.is_none(), "is unparameterized");
                            Some(value)
                        }
                        Change::Spawn(_) | Change::Close(_) => None,
                    }) else {
                        return vec![];
                    };

                    let v: f64 = parse_float(v);

                    vec![PlotUpdate::UnparamValue {
                        plot_id,
                        line_id,
                        value: v,
                    }]
                }
                OutputReference::Parameterized(idx) => {
                    let Some(&plot_id) = self.param_plot_indices.get(&idx) else {
                        return vec![];
                    };

                    changes
                        .into_iter()
                        .filter_map(|change| match change {
                            Change::Value(parameter, v) => {
                                assert!(parameter.is_some(), "is parameterized");
                                let value: f64 = parse_float(v);
                                Some((parameter.unwrap(), value))
                            }
                            Change::Spawn(_) | Change::Close(_) => None,
                        })
                        .map(|(param, value)| {
                            let param_str = format_param(&param);
                            PlotUpdate::ParamValue {
                                plot_id,
                                param,
                                param_str,
                                value,
                            }
                        })
                        .collect()
                }
            })
            .collect();
        Ok(VisRecord { ts, updates })
    }
}

fn format_param(p: &[Value]) -> String {
    p.iter().map(|p| p.to_string()).join(", ")
}

pub struct VisSink {
    factory: VisFactory,
    handle: AppHandle,
}

impl VerdictsSink<Incremental, RelativeFloat> for VisSink {
    type Error = Infallible;

    type Return = ();

    type Factory = VisFactory;

    fn sink(&mut self, verdict: VisRecord) -> Result<Self::Return, Self::Error> {
        if !verdict.updates.is_empty() {
            self.handle.emit("vis_update", verdict).unwrap();
        }
        Ok(())
    }

    fn factory(&mut self) -> &mut Self::Factory {
        &mut self.factory
    }
}

#[derive(ValueFactory)]
pub(crate) struct MonitorEvent;

pub(crate) fn run_monitor(
    mir: RtLolaMir,
    vis_config: VisConfig,
    input_queue: Receiver<Event>,
    handle: AppHandle,
) {
    // let num_inputs = mir.inputs.len();
    // let mut monitor = ConfigBuilder::new()
    //     .with_ir(mir)
    //     .online()
    //     .output_time::<RelativeFloat>()
    //     .with_vector_events()
    //     .with_verdict::<Incremental>()
    //     .queued_monitor_with_data(num_inputs);

    // let output_queue = monitor.output_queue();
    // let mut sink = vis_config.sink(handle);

    // thread::spawn(move || {
    //     while let Ok(verdict) = output_queue.recv() {
    //         sink.sink_verdict(verdict.ts, verdict.verdict).unwrap();
    //     }
    // });

    // monitor.start().unwrap();
    // while let Ok(event) = input_queue.recv() {
    //     monitor.accept_event(event, ()).unwrap();
    // }
    // monitor.end().unwrap();
}
