/**
 * The netlist editor. This is a stub: a plain text field that keeps the whole
 * interface of `EditorHandle`. CodeMirror 6 is installed for the real one.
 */

import type { Diagnostic, EditorEvents, EditorHandle, EditorOptions, Mount } from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import "./editor.css";

export const mountEditor: Mount<EditorOptions, EditorHandle> = (element, options) => {
  const events = new Emitter<EditorEvents>();
  let files = options.document.files;
  const text = h("textarea", {
    class: "editor-text paper",
    "aria-label": "Netlist",
    spellcheck: "false",
  });
  text.value = options.document.text;
  const messages = h("ul", { class: "editor-messages", "aria-label": "Messages" });
  const run = h("button", { class: "button button-run", type: "button" }, "Run");
  const stop = h("button", { class: "button button-stop", type: "button", disabled: true }, "Stop");
  const root = h("div", { class: "editor" }, h("div", { class: "editor-bar" }, run, stop), text, messages);
  element.replaceChildren(root);

  const getDocument = () => ({ text: text.value, files });
  text.addEventListener("input", () => events.emit("change", getDocument()));
  run.addEventListener("click", () => events.emit("run", undefined));
  stop.addEventListener("click", () => events.emit("stop", undefined));

  function show(diagnostics: Diagnostic[]): void {
    const line = ({ severity, message, hint, place }: Diagnostic) =>
      h("li", { class: severity }, `${place ? `Line ${place.line}: ` : ""}${message}`, hint ? ` (${hint})` : "");
    messages.replaceChildren(...diagnostics.map(line));
  }

  return {
    on: events.on.bind(events),
    getDocument,
    setDocument(document) {
      text.value = document.text;
      files = document.files;
    },
    setReport: (report) => show(report.diagnostics),
    setDiagnostics: show,
    setRunning(running) {
      stop.disabled = !running;
    },
    reveal(place) {
      if (place.file !== null) return;
      text.focus();
      text.setSelectionRange(place.from, place.to);
    },
    focus: () => text.focus(),
    destroy() {
      events.clear();
      root.remove();
    },
  };
};
