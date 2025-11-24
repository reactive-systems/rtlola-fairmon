import ace from "brace";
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

export let editor;

document.addEventListener("DOMContentLoaded", () => {
  editor = ace.edit("spec_editor");
  console.log(editor);
  editor.getSession().setMode("ace/mode/rtlola");
  // editor.setTheme('ace/theme/cloud9_day');
});
