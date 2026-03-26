import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from '@tauri-apps/plugin-dialog';
import Plotly from "plotly.js-dist";
import "bootstrap/dist/css/bootstrap.min.css";
import "bootstrap";
import { Toast } from "bootstrap";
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
  const plot_divs = document.getElementById("plots");
  const plot_div = plot_divs.children[plot_id];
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

const throttles = {};

function enqueue_point(plot_id, series_id, x, y) {
  if (!throttles[plot_id]) {
    throttles[plot_id] = {
      last: 0,
      x: {},
      y: {}
    };
  }
  const th = throttles[plot_id];

  if (!th.x[series_id]) {
    th.x[series_id] = [];
    th.y[series_id] = [];
  }

  th.x[series_id].push(x);
  th.y[series_id].push(y);

  if (!th.timer) {
    th.timer = setTimeout(() => {
      flush(plot_id);
      th.timer = null;
    }, 200);
  }
}

function flush(plot_id) {
  const th = throttles[plot_id];
  if (!th) return;

  const plot_divs = document.getElementById("plots");
  const plot_div = plot_divs.children[plot_id];
  const retain = get_retain(plot_id);

  const xs = [];
  const ys = [];
  const ids = [];

  for (const k in th.x) {
    ids.push(Number(k));
    xs.push(th.x[k]);
    ys.push(th.y[k]);
  }

  if (ids.length > 0) {
    Plotly.extendTraces(plot_div, { x: xs, y: ys }, ids, retain);
  }

  th.x = {};
  th.y = {};
}

function update_unparameterized(plot_id, series_id, value, ts) {
  enqueue_point(plot_id, series_id, ts, value);
}

function update_parameterized(plot_id, instance, value, ts) {
  let plot_divs = document.getElementById("plots");
  let plot_div = plot_divs.children[plot_id];

  if (!parameterized_mapping[plot_id].has(instance)) {
    let new_id = plot_div.data.length;
    parameterized_mapping[plot_id].set(instance, new_id);
    Plotly.addTraces(plot_div, {
      x: [],
      y: [],
      mode: "points+line",
      name: instance.toString()
    });
  }

  let sid = parameterized_mapping[plot_id].get(instance);
  enqueue_point(plot_id, sid, ts, value);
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
  console.log(payload);
  let ts = typeof payload.ts === "string" ? new Date(payload.ts) : payload.ts;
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
function createMultiSelect(opts) {
  const { checkbox, tagBox, dropdown } = opts;
  let selected = [];

  function refresh() {
    tagBox.innerHTML = '';
    selected.forEach(v => {
      const t = document.createElement('span');
      t.className = 'tag';
      t.innerHTML = v.label + '<button data-remove="' + v.value + '">x</button>';
      tagBox.appendChild(t);
    });
  }

  function updateState() {
    if (checkbox.checked) {
      tagBox.style.pointerEvents = 'auto';
      tagBox.style.opacity = '1';
    } else {
      dropdown.classList.remove('show');
      tagBox.style.pointerEvents = 'none';
      tagBox.style.opacity = '0.5';
    }
  }

  tagBox.addEventListener('click', e => {
    if (!checkbox.checked) return;
    dropdown.classList.toggle('show');

    const remove = e.target.dataset.remove;
    if (remove) {
      selected = selected.filter(x => x.value !== remove);
      refresh();
    }
  });

  dropdown.addEventListener('click', e => {
    const v = e.target.dataset.value;
    if (!v) return;
    const label = e.target.textContent.trim();
    if (!selected.find(x => x.value === v)) {
      selected.push({ value: v, label });
      refresh();
    }
  });

  document.addEventListener('click', e => {
    if (!tagBox.contains(e.target) && !dropdown.contains(e.target)) {
      dropdown.classList.remove('show');
    }
  });

  checkbox.addEventListener('change', updateState);
  updateState();

  return selected;
}

let selected_language = createMultiSelect({
  checkbox: document.querySelector('#APIanalysisLanguage'),
  tagBox: document.querySelector('#tagBoxLanguage'),
  dropdown: document.querySelector('#APIlangDropdown')
});

let selected_platform = createMultiSelect({
  checkbox: document.querySelector('#APIanalysisPlatform'),
  tagBox: document.querySelector('#tagBoxPlatform'),
  dropdown: document.querySelector('#APIplatformDropdown')
});


flatpickr("#APIfrom", {});
flatpickr("#APIto", {});

// start monitor

start_btn.addEventListener("click", async () => {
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
      full: true,
      decision: document.getElementById("APIanalysisDecision").checked,
      languages: langCheckbox.checked ? selected_language.map(x => x.value): []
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
  }

  console.log(sourceConfig);

  try {
    await invoke("run_monitor_cmd", {
      spec,
      sourceConfig,
    });
    start_btn.disabled = true;
    stop_btn.disabled = false;
  } catch (e) {
    console.log(e);
    const [title, msg] = e;
    showToast(title, msg);
  };
});

function showToast(title, message) {
  const container = document.getElementById("toast-container");

  const toastEl = document.createElement("div");
  toastEl.className = `toast align-items-center border-0`;
  toastEl.role = "alert";

  toastEl.innerHTML = `
    <div class="toast-header text-bg-warning">
    <strong class="me-auto">${title}</strong>
    <button class="btn-close me-2 m-auto" data-bs-dismiss="toast"></button>
    </div>
    <div class="toast-body">${message}</div>
  `;

  container.appendChild(toastEl);

  const toast = new Toast(toastEl, {
    delay: 5000
  });

  toast.show();

  toastEl.addEventListener("hidden.bs.toast", () => {
    toastEl.remove();
  });
}

listen("show-error", ({payload: [title, msg]}) => {
  showToast(title, msg);
});

listen("monitor-stopped", () => {
  console.log("stopped monitor");
  stop_btn.disabled = true;
  start_btn.disabled = false;
});