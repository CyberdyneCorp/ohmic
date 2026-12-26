/** How CodeMirror is set up for netlists. */

import {
  acceptCompletion,
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  completionStatus,
  moveCompletionSelection,
  selectedCompletionIndex,
} from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { linter, lintKeymap } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { EditorState, type Extension, Prec } from "@codemirror/state";
import {
  drawSelection,
  dropCursor,
  EditorView,
  highlightActiveLine,
  hoverTooltip,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import type { NetlistDocument } from "../contracts";
import { h } from "../dom";
import { completionSource } from "./completion";
import { type Explanation, explainAt } from "./hover";
import { netlistLanguage } from "./language";

/** Buttons of the page start with a capital. */
const PHRASES = {
  ...{ next: "Next", previous: "Previous", "match case": "Match case", regexp: "Pattern" },
  ...{ "by word": "Whole word", replace: "Replace", "replace all": "Replace all" },
};

export interface SetupOptions {
  /** The file, or `null` for the netlist itself. */
  file: string | null;
  document(): NetlistDocument;
  signals(): string[];
  run(): void;
}

/** Tab takes the first suggestion. Without a list it moves on, as in every page. */
function takeSuggestion(view: EditorView): boolean {
  if (completionStatus(view.state) !== "active") return false;
  if (selectedCompletionIndex(view.state) === null) moveCompletionSelection(true)(view);
  return acceptCompletion(view);
}

/** Opens beside the page, which may hold a circuit that nobody saved. */
export const readMore = (address: string): HTMLElement =>
  h("a", { href: address, target: "_blank" }, "Read more");

export function explanationBox({ title, syntax, text, address }: Explanation): HTMLElement {
  const box = h("div", { class: "editor-explanation" }, h("strong", {}, title));
  if (syntax) box.append(h("code", {}, syntax));
  if (text) box.append(h("p", {}, text));
  if (address) box.append(readMore(address));
  return box;
}

export function setup({ file, document, signals, run }: SetupOptions): Extension {
  const runNow = () => {
    run();
    return true;
  };
  return [
    Prec.highest(
      keymap.of([
        { key: "Mod-Enter", run: runNow },
        { key: "Ctrl-Enter", run: runNow },
        { key: "Tab", run: takeSuggestion },
      ]),
    ),
    lineNumbers(),
    netlistLanguage(file === null),
    history(),
    drawSelection(),
    dropCursor(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    closeBrackets(),
    search({ top: true }),
    EditorState.phrases.of(PHRASES),
    // Messages come from the simulator; this only shows them.
    linter(null),
    autocompletion({
      override: [completionSource(() => ({ document: document(), file, signals: signals() }))],
      // Enter always ends the line, unless a suggestion was chosen with the arrows.
      selectOnOpen: false,
      // A quick Tab must take the suggestion, not leave the editor.
      interactionDelay: 0,
      icons: false,
    }),
    hoverTooltip((_view, position) => {
      const found = explainAt(document(), file, position);
      if (!found) return null;
      const { from, to } = found;
      return { pos: from, end: to, above: true, create: () => ({ dom: explanationBox(found) }) };
    }),
    keymap.of([
      ...closeBracketsKeymap,
      ...completionKeymap,
      ...searchKeymap,
      ...lintKeymap,
      ...historyKeymap,
      ...defaultKeymap,
    ]),
    EditorView.contentAttributes.of({
      "aria-label": file === null ? "Netlist" : `Netlist file ${file}`,
      tabindex: "0",
    }),
  ];
}
