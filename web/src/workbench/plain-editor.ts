/** A text field with the interface of the editor, for the tests of the bench. */

import type { EditorEvents, EditorHandle, EditorOptions, Mount } from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";

export const mountPlainEditor: Mount<EditorOptions, EditorHandle> = (element, options) => {
  const events = new Emitter<EditorEvents>();
  let { files } = options.document;
  const text = h("textarea", { class: "plain" });
  text.value = options.document.text;
  const getDocument = () => ({ text: text.value, files });
  text.addEventListener("input", () => events.emit("change", getDocument()));
  element.replaceChildren(text);
  return {
    on: events.on.bind(events),
    getDocument,
    setDocument(document) {
      text.value = document.text;
      files = document.files;
    },
    setReport() {},
    setDiagnostics() {},
    setRunning() {},
    reveal: ({ from, to }) => text.setSelectionRange(from, to),
    focus: () => text.focus(),
    destroy() {
      events.clear();
      text.remove();
    },
  };
};
