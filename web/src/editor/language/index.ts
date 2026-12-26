/** The netlist language for CodeMirror. */

import {
  bracketMatching,
  codeFolding,
  foldGutter,
  foldKeymap,
  foldService,
  HighlightStyle,
  type StreamParser,
  StreamLanguage,
  syntaxHighlighting,
} from "@codemirror/language";
import type { Extension, Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { Tag } from "@lezer/highlight";
import { foldableBlocks } from "./folding";
import { type LineState, startState, type Token, type TokenStyle, tokenizeLine } from "./tokenizer";

const STYLES = [
  ...["title", "comment", "command", "invalid", "element", "node", "number", "name"],
  ...["keyword", "function", "constant", "string", "operator", "punctuation"],
] as Exclude<TokenStyle, "text">[];

const TAGS = Object.fromEntries(STYLES.map((style) => [style, Tag.define(style)]));

const highlighting = HighlightStyle.define(
  STYLES.flatMap((style) => {
    const tag = TAGS[style];
    return tag ? [{ tag, class: `netlist-${style}` }] : [];
  }),
);

interface StreamState {
  line: LineState;
  tokens: Token[];
}

function parser(hasTitle: boolean): StreamParser<StreamState> {
  return {
    name: "spice",
    tokenTable: TAGS,
    languageData: { commentTokens: { line: "*" } },
    startState: () => ({ line: startState(hasTitle), tokens: [] }),
    copyState: (state) => ({ ...state }),
    blankLine(state) {
      state.line = tokenizeLine("", state.line).state;
    },
    token(stream, state) {
      if (stream.sol()) {
        const { tokens, state: next } = tokenizeLine(stream.string, state.line);
        state.tokens = tokens;
        state.line = next;
      }
      const token = state.tokens.find(({ to }) => to > stream.pos);
      if (!token) {
        stream.skipToEnd();
        return null;
      }
      const isInside = token.from <= stream.pos;
      stream.pos = isInside ? token.to : token.from;
      return isInside ? token.style : null;
    },
  };
}

const netlist = StreamLanguage.define(parser(true));
const included = StreamLanguage.define(parser(false));

function folding(hasTitle: boolean): Extension {
  const known = new WeakMap<Text, Map<number, { from: number; to: number }>>();
  return foldService.of(({ doc }, lineStart) => {
    let blocks = known.get(doc);
    if (!blocks) {
      blocks = foldableBlocks(doc.toString(), hasTitle);
      known.set(doc, blocks);
    }
    return blocks.get(lineStart) ?? null;
  });
}

function foldMarker(isOpen: boolean): HTMLElement {
  const marker = document.createElement("span");
  marker.className = "netlist-fold";
  marker.dataset["open"] = String(isOpen);
  marker.title = isOpen ? "Fold" : "Unfold";
  return marker;
}

/** An included file has no title line. */
export function netlistLanguage(hasTitle: boolean): Extension {
  return [
    hasTitle ? netlist : included,
    syntaxHighlighting(highlighting),
    folding(hasTitle),
    codeFolding(),
    foldGutter({ markerDOM: foldMarker }),
    keymap.of(foldKeymap),
    bracketMatching(),
    EditorView.contentAttributes.of({ autocapitalize: "off", autocorrect: "off", spellcheck: "false" }),
  ];
}
