import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from '@tauri-apps/plugin-dialog';
import Plotly from "plotly.js-dist";
import "bootstrap/dist/css/bootstrap.min.css";
import "bootstrap";
import flatpickr from "flatpickr";
import "flatpickr/dist/flatpickr.min.css";
import { editor } from "./editor";
import "./rtlola_highlight_rules";

let plot_config;
let parameterized_mapping;

function init_plots(config) {
  plot_config = config;
  let plots_div = document.getElementById("plots");
  plots_div.innerHTML = "";
  parameterized_mapping = [];

  let i = 0;
  for (let plot of config.plots) {
    let plotDiv = document.createElement("div");
    plotDiv.id = "plot-" + i;
    plotDiv.classList.add("plot");
    plots_div.appendChild(plotDiv);

    let traces = [];
    parameterized_mapping.push(new Map());

    if (plot.mode.type == "Unparameterized") {
      for (let line of plot.mode.lines) {
        traces.push({
          x: [],
          y: [],
          mode: "points+line",
          name: line.name,
        });
      }
    } else if (plot.mode.type == "Parameterized") {
      // do nothing
    } else {
      console.log("unsupported plot type");
    }

    let layout = {
      title: { text: plot.name },
      // xaxis: { title: { text: "Time" }},
      // yaxis: { title: { text: plot.name }},
      autosize: true,
      showlegend: true,
      margin: { l: 30, r: 20, t: 45, b: 25 },
      shapes: []
    };

    if (plot.threshold) {
      console.log(plot.threshold);
      layout.shapes.push({
        type: 'line',
        xref: 'paper',
        x0: 0,
        x1: 1,
        y0: plot.threshold,
        y1: plot.threshold,
        line: {
          color: 'rgb(100,100,100)',
          width: 2,
          dash: 'dot'
        }
      });
    }

    Plotly.newPlot(plotDiv.id, traces, layout);
    i += 1;
  }
}

function get_retain(plot_id) {
  if (plot_config.plots[plot_id].retention_strategy.type === "None") {
    return null;
  } else if (plot_config.plots[plot_id].retention_strategy.type === "Values") {
    return plot_config.plots[plot_id].retention_strategy.values;
  } else if (
    plot_config.plots[plot_id].retention_strategy.type === "Duration"
  ) {
    let duration = plot_config.plots[plot_id].retention_strategy.duration;
    let remove = 0;
    for (let old_ts of plot_div.data[series_id].x) {
      if (old_ts < ts - duration) {
        remove += 1;
      } else {
        break;
      }
    }
    return plot_div.data[series_id].x.length + 1 - remove;
  } else {
    console.log("unsupported retention strategy");
  }
}

function update_unparameterized(plot_id, series_id, value, ts) {
  let plot_divs = document.getElementById("plots");
  let plot_div = plot_divs.children[plot_id];
  let retain = get_retain(plot_id);
  Plotly.extendTraces(
    plot_div.id,
    { x: [[ts]], y: [[value]] },
    [series_id],
    retain
  );
}

function update_parameterized(plot_id, instance, value, ts) {
  let plot_divs = document.getElementById("plots");
  let plot_div = plot_divs.children[plot_id];
  let retain = get_retain(plot_id);
  if (!parameterized_mapping[plot_id].has(instance)) {
    let new_id = plot_div.data.length;
    parameterized_mapping[plot_id].set(instance, new_id);
    Plotly.addTraces(plot_div, {
      x: [],
      y: [],
      mode: "points+line",
      name: instance.toString(),
    });
  }
  Plotly.extendTraces(
    plot_div,
    { x: [[ts]], y: [[value]] },
    [parameterized_mapping[plot_id].get(instance)],
    retain
  );
}

function update_trigger(plot_id, trigger_id, ts) {
  let plot_divs = document.getElementById("plots");
  let plot_div = plot_divs.children[plot_id];

  let vline = {
    type: 'line',
    yref: 'paper',
    x0: ts,
    x1: ts,
    y0: 0,
    y1: 1,
    layer: 'below',
    line: { color: "rgba(255,0,0,0.3)", width: 2 }
  };

  let shapes = plot_div.layout.shapes;
  shapes.push(vline);

  Plotly.update(plot_div, {}, { shapes });
}

listen("init_plots", ({ payload }) => {
  init_plots(payload);
});

listen("vis_update", ({ payload }) => {
  let ts = new Date(payload.ts);
  for (let update of payload.updates) {
    if (update.type === "UnparamValue") {
      let plot_id = update.plot_id;
      let series_id = update.line_id;
      let value = update.value;
      update_unparameterized(plot_id, series_id, value, ts);
    } else if (update.type === "ParamValue") {
      let plot_id = update.plot_id;
      let instance = update.param_str;
      let value = update.value;
      update_parameterized(plot_id, instance, value, ts);
    } else if (update.type === "Trigger") {
      let plot_id = update.plot_id;
      let trigger_id = update.trigger_id;
      update_trigger(plot_id, trigger_id, ts);
    } else {
      console.log("unsupported update kind", update.type);
    }
  }
});

window.addEventListener("resize", () => {
  document.querySelectorAll(".plot").forEach((div) => {
    Plotly.Plots.resize(div);
  });
});

document.addEventListener("DOMContentLoaded", () => {
  spec_form.style.display = "none";
  source_form.style.display = "none";
  invoke("dom_loaded");
});

let source_btn = document.getElementById("source_btn");
let source_form = document.getElementById("source_form");
let spec_btn = document.getElementById("spec_btn");
let spec_form = document.getElementById("spec_editor_page");

source_btn.addEventListener("click", () => {
  source_form.style.display =
    source_form.style.display === "none" ? "block" : "none";
  spec_form.style.display = "none";
});

spec_btn.addEventListener("click", () => {
  spec_form.style.display =
    spec_form.style.display === "none" ? "block" : "none";
  source_form.style.display = "none";
});

let start_btn = document.getElementById("start_monitor_btn");
start_btn.addEventListener("click", () => {
  spec_form.style.display = "none";
  source_form.style.display = "none";
});

let stop_btn = document.getElementById("stop_monitor_btn");
stop_btn.addEventListener("click", () => {
  spec_form.style.display = "none";
  source_form.style.display = "none";
  invoke("stop_monitor_cmd");
});


let select_btn = document.getElementById("csv-file-select");
select_btn.addEventListener("click", async () => {
  const filePath = await open({
    multiple: false,
    filters: [{ name: 'CSV', extensions: ['csv'] }]
  })
  if (filePath) {
    document.getElementById("csv-file").value = filePath;
  }
});

// API form
const tagBox = document.querySelector('#tagBox');
const langDropdown = document.querySelector('#APIlangDropdown');
const langCheckbox = document.querySelector('#APIanalysisLanguage');

let selected = [];

function refreshTags() {
  tagBox.innerHTML = '';
  selected.forEach(v => {
    const t = document.createElement('span');
    t.className = 'tag';
    t.innerHTML = v.label + '<button data-remove="' + v.value + '">x</button>';
    tagBox.appendChild(t);
  });
}

function updateTagBoxState() {
  if (langCheckbox.checked) {
    tagBox.style.pointerEvents = 'auto';
    tagBox.style.opacity = '1';
  } else {
    langDropdown.classList.remove('show');
    tagBox.style.pointerEvents = 'none';
    tagBox.style.opacity = '0.5';
  }
}

tagBox.addEventListener('click', () => {
  if (!langCheckbox.checked) return;
  langDropdown.classList.toggle('show');
});

langDropdown.addEventListener('click', e => {
  if (!e.target.dataset.value) return;
  const value = e.target.dataset.value;
  const label = e.target.textContent.trim();

  if (!selected.find(x => x.value === value)) {
    selected.push({value, label});
    refreshTags();
  }
});

tagBox.addEventListener('click', e => {
  const remove = e.target.dataset.remove;
  if (!remove) return;
  selected = selected.filter(x => x.value !== remove);
  refreshTags();
});

document.addEventListener('click', e => {
  if (!tagBox.contains(e.target) && !langDropdown.contains(e.target)) {
    langDropdown.classList.remove('show');
  }
});

document.querySelectorAll('input[name="analysis"]').forEach(cb => {
  cb.addEventListener('change', updateTagBoxState);
});

flatpickr("#APIfrom", {});
flatpickr("#APIto", {});

// start monitor

start_btn.addEventListener("click", () => {
  let spec = editor.getValue();

  let activeTab = document.querySelector(".nav-link.active").id;
  let sourceConfig;
  if (activeTab == "tab3-tab") {
    let path = document.getElementById("csv-file").value;

    let delay;
    if (document.getElementById("trace-no-delay").checked) {
      delay = { type: "None" };
    } else if (document.getElementById("trace-time-column").checked) {
      delay = { type: "TimeColumn" };
    } else if (document.getElementById("trace-uniform-delay").checked) {
      let duration = parseInt(
        document.getElementById("trace-uniform-duration").value,
        0
      );
      delay = { type: "Uniform", duration };
    }
    let time_format = document.getElementById("traceTimeFormat").value;

    sourceConfig = {
      type: "Csv",
      path,
      delay,
      time_format
    };
  } else if (activeTab == "tab1-tab") {
    let from = document.getElementById("APIfrom").value;
    let to = document.getElementById("APIto").value;
    let pagesize = parseInt(document.getElementById("APIpagesize").value, 10);
    let langCheckbox = document.getElementById("APIanalysisLanguage");
    let analysis = {
      full: document.getElementById("APIanalysisFull").checked,
      decision: document.getElementById("APIanalysisDecision").checked,
      languages: langCheckbox.checked ? selected.map(x => x.value): []
    };
    let key = document.getElementById("APIkey").value;

    sourceConfig = {
      type: "EuApi",
      from,
      to,
      pagesize,
      analysis,
      key
    }
  } else if (activeTab == "tab2-tab") {
    // TODO!
  }

  console.log(sourceConfig);

  invoke("run_monitor_cmd", {
    spec,
    sourceConfig,
  });
});
