use std::{collections::HashMap, convert::Infallible};

use itertools::Either;
use itertools::Itertools;
use rtlola_io_plugins::outputs::{factory::VerdictFactory, Change, Incremental, VerdictsSink};
use rtlola_io_plugins::rtlola_frontend::mir::OutputKind;
use rtlola_io_plugins::rtlola_frontend::mir::OutputReference;
use rtlola_io_plugins::rtlola_frontend::RtLolaMir;
use rtlola_io_plugins::time::AbsoluteFloat;
use rtlola_io_plugins::time::AbsoluteRfc;
use rtlola_io_plugins::time::OutputTimeRepresentation;
use rtlola_io_plugins::value::Value;
use serde::Deserialize;
use serde::Serialize;
use tauri::AppHandle;
use tauri::Emitter;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisConfig {
    pub(crate) plots: Vec<PlotConfig<PlotMode>>,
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
    triggers: Vec<usize>,
    threshold: Option<f64>,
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
            triggers: value.triggers,
            threshold: None,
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
            triggers: value.triggers,
            threshold: None,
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
            triggers: Vec::new(),
            threshold: None,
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

    pub fn add_trigger(mut self, trigger_idx: usize) -> Self {
        self.triggers.push(trigger_idx);
        self
    }

    pub fn set_threshold(mut self, threshold: f64) -> Self {
        self.threshold = Some(threshold);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UnparameterizedLineConfig {
    name: String,
    source: OutputReference,
}

impl VisConfig {
    pub fn sink<T: OutputTimeRepresentation>(
        self,
        handle: AppHandle,
        ir: &RtLolaMir,
    ) -> VisSink<T> {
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

        let trigger_indices = self
            .plots
            .iter()
            .enumerate()
            .flat_map(|(i, plot)| {
                plot.triggers.iter().map(move |trigger_idx| {
                    (
                        (*trigger_idx, ir.triggers[*trigger_idx].output_reference),
                        i,
                    )
                })
            })
            .fold(
                HashMap::<_, Vec<_>>::new(),
                |mut map, (trigger_idx, plot_id)| {
                    assert!(
                        matches!(trigger_idx.1, OutputReference::Unparameterized(_)),
                        "currently only unparameterized triggers are supported"
                    );
                    map.entry(trigger_idx).or_default().push(plot_id);
                    map
                },
            )
            .into_iter()
            .map(|((trigger_idx, sr), plots)| (sr, (trigger_idx, plots)))
            .collect();

        let factory = VisFactory {
            unparam_line_indices,
            param_plot_indices,
            trigger_indices,
            time: T::default(),
        };

        VisSink { factory, handle }
    }

    pub fn parse_tags(mir: &RtLolaMir) -> Result<VisConfig, String> {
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

                        match output.kind {
                            OutputKind::NamedOutput(_) => {
                                match &mut plot.mode {
                                    PlotMode::Unparameterized(plot) => {
                                        plot.lines.push(UnparameterizedLineConfig {
                                            name: output.name.clone(),
                                            source: output.reference,
                                        })
                                    }
                                    PlotMode::Parameterized(_) => return Err(
                                        "Attempted to mix unparameterized and parameterized in the same plot".into()
                                    ),
                                }
                            },
                            OutputKind::Trigger(idx) => {
                                plot.triggers.push(idx);
                            }
                        }
                    }
                    OutputReference::Parameterized(_) => {
                        if plots.contains_key(&plot_name) {
                            return Err("duplicated parameterized plot".into());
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
                    let height = height
                        .as_ref()
                        .ok_or_else(|| "height tag has to have value".to_string())?;
                    let height: f64 = height
                        .parse()
                        .map_err(|e| format!("error parsing height tag: {e}"))?;
                    plot.height = height;
                }

                if let Some(retain_values) = output.tags.get("retain_values") {
                    let retain_values = retain_values
                        .as_ref()
                        .ok_or_else(|| "retain_values has to have value".to_string())?;
                    let retain_values: usize = retain_values
                        .parse()
                        .map_err(|e| format!("error parsing retain_values tag: {e}"))?;
                    plot.retention_strategy = RetentionStrategy::Values {
                        values: retain_values,
                    };
                }

                if let Some(retain_duration) = output.tags.get("retain_duration") {
                    let retain_duration = retain_duration
                        .as_ref()
                        .ok_or_else(|| "retain_duration has to have value".to_string())?;
                    let retain_duration: f64 = retain_duration
                        .parse()
                        .map_err(|e| format!("error parsing retain_duration tag: {e}"))?;
                    plot.retention_strategy = RetentionStrategy::Duration {
                        duration: retain_duration,
                    };
                }

                if let Some(threshold) = output.tags.get("threshold") {
                    let threshold = threshold
                        .as_ref()
                        .ok_or_else(|| "threshold has to have a value")?;
                    let threshold: f64 = threshold
                        .parse()
                        .map_err(|e| format!("error parsing threshold tag: {e}"))?;
                    plot.threshold = Some(threshold);
                }
            }
        }

        Ok(VisConfig {
            plots: plots.into_values().collect(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct VisFactory<T: OutputTimeRepresentation> {
    unparam_line_indices: HashMap<usize, (usize, usize)>,
    param_plot_indices: HashMap<usize, usize>,
    /// maps output reference to trigger reference and a set of plot indices
    trigger_indices: HashMap<OutputReference, (usize, Vec<usize>)>,
    time: T,
}

impl<T: OutputTimeRepresentation> VisFactory<T> {
    fn set_time<T2: OutputTimeRepresentation>(self) -> VisFactory<T2> {
        let VisFactory {
            unparam_line_indices,
            param_plot_indices,
            trigger_indices,
            time: _,
        } = self;
        VisFactory {
            unparam_line_indices,
            param_plot_indices,
            trigger_indices,
            time: T2::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisRecord<T> {
    ts: T,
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
    Trigger {
        plot_id: usize,
        trigger_id: usize,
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
        Value::Time(_) | Value::Duration(_) => unimplemented!(),
        Value::None => unreachable!(),
    }
}

pub trait DisplayTime {
    type Ty: Serialize + Clone;
    fn convert_to_display<T: OutputTimeRepresentation>(time: &mut T, i: T::InnerTime) -> Self::Ty;
}

impl DisplayTime for AbsoluteRfc {
    type Ty = String;
    fn convert_to_display<T: OutputTimeRepresentation>(time: &mut T, i: T::InnerTime) -> Self::Ty {
        time.to_string(i)
    }
}

impl DisplayTime for AbsoluteFloat {
    type Ty = f64;
    fn convert_to_display<T: OutputTimeRepresentation>(time: &mut T, i: T::InnerTime) -> Self::Ty {
        time.convert_from(i).as_secs_f64()
    }
}

impl<T: OutputTimeRepresentation + DisplayTime> VerdictFactory<Incremental, T> for VisFactory<T> {
    type Record = VisRecord<T::Ty>;

    type Error = Infallible;

    fn get_verdict(
        &mut self,
        rec: Incremental,
        ts: T::InnerTime,
    ) -> Result<Self::Record, Self::Error> {
        let ts = T::convert_to_display(&mut self.time, ts);
        let updates =
            rec.0
                .into_iter()
                .flat_map(|(sr, changes)| match sr {
                    OutputReference::Unparameterized(idx) => {
                        let Some(v) = changes.into_iter().find_map(|change| match change {
                            Change::Value(values, value) => {
                                assert!(values.is_none(), "is unparameterized");
                                Some(value)
                            }
                            Change::Spawn(_) | Change::Close(_) => None,
                        }) else {
                            return vec![];
                        };

                        self.trigger_indices
                            .get(&sr)
                            .into_iter()
                            .flat_map(|(trigger_id, plot_ids)| {
                                plot_ids.iter().map(|&plot_id| PlotUpdate::Trigger {
                                    plot_id,
                                    trigger_id: *trigger_id,
                                })
                            })
                            .chain(self.unparam_line_indices.get(&idx).map(
                                |&(plot_id, line_id)| {
                                    let v: f64 = parse_float(v);
                                    PlotUpdate::UnparamValue {
                                        plot_id,
                                        line_id,
                                        value: v,
                                    }
                                },
                            ))
                            .collect()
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

pub struct VisSink<T: OutputTimeRepresentation = AbsoluteFloat> {
    factory: VisFactory<T>,
    handle: AppHandle,
}

impl VisSink {
    pub fn set_time<T2: OutputTimeRepresentation>(self) -> VisSink<T2> {
        VisSink {
            factory: self.factory.set_time::<T2>(),
            handle: self.handle,
        }
    }
}

impl<T: OutputTimeRepresentation + DisplayTime> VerdictsSink<Incremental, T> for VisSink<T> {
    type Error = Infallible;

    type Return = ();

    type Factory = VisFactory<T>;

    fn sink(&mut self, verdict: VisRecord<T::Ty>) -> Result<Self::Return, Self::Error> {
        if !verdict.updates.is_empty() {
            self.handle.emit("vis_update", verdict).unwrap();
        }
        Ok(())
    }

    fn factory(&mut self) -> &mut Self::Factory {
        &mut self.factory
    }
}
