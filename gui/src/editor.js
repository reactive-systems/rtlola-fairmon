import * as ace from "brace";
import "brace/mode/javascript";
import "brace/theme/monokai";
import { invoke } from "@tauri-apps/api/core";

ace.define(
  "ace/mode/rtlola",
  [
    "require",
    "exports",
    "module",
    "ace/lib/oop",
    "ace/mode/text",
    "ace/mode/rtlola_highlight_rules",
  ],
  function (acequire, exports, module) {
    var oop = acequire("../lib/oop");
    var TextMode = acequire("./text").Mode;
    var RTLolaHighlightRules = acequire(
      "./rtlola_highlight_rules"
    ).RTLolaHighlightRules;

    var Mode = function () {
      this.HighlightRules = RTLolaHighlightRules;
      this.$behaviour = this.$defaultBehaviour;
    };
    oop.inherits(Mode, TextMode);

    (function () {
      this.lineCommentStart = "//";
      this.blockComment = { start: "/*", end: "*/" };
      // Extra logic goes here.
      this.$id = "ace/mode/rtlola";
    }).call(Mode.prototype);

    exports.Mode = Mode;
  }
);

let editor;

document.addEventListener("DOMContentLoaded", () => {
  editor = ace.edit("spec_editor");
  console.log(editor);
  editor.getSession().setMode("ace/mode/rtlola");
  // editor.setTheme('ace/theme/cloud9_day');
});

let start_btn = document.getElementById("start_monitor_btn");
start_btn.addEventListener("click", () => {
  let spec = editor.getValue();
  let path = document.getElementById("csv-file").value;

  let delay;
  if (document.getElementById("trace-no-delay").checked) {
    delay = { type: "None" };
  } else if (document.getElementById("trace-time-column").checked) {
    delay = { type: "TimeColumn" };
  } else if (document.getElementById("trace-uniform-delay").checked) {
    let duration = parseInt(document.getElementById("trace-uniform-duration").value, 0);
    delay = { type: "Uniform", duration };
  }

  let sourceConfig = {
    type: "Csv",
    path,
    delay,
  };
  invoke("run_monitor_cmd", {
    spec,
    sourceConfig,
  });
});
