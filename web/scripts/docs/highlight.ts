/** Colours for code blocks. The tokens are coarse on purpose: enough to read by, and nothing to maintain. */

import { deckTokens } from "../../src/site/controls/tokens.ts";
import { escape } from "../html.ts";

interface Language {
  comment: RegExp;
  /** Words with spaces between them, or how they look. */
  keywords: string | RegExp;
}

const RUST =
  "as async await break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while";
const SCRIPT =
  "as async await break case catch class const continue else export extends false finally for from function if import in interface let new null of return switch this throw true try type undefined while";
const PYTHON =
  "and as assert break class continue def del elif else except False finally for from if import in is lambda None not or pass raise return True try while with yield";
const C =
  "bool break case char const continue default do double else enum extern false float for if int int32_t long return signed size_t sizeof static struct switch true typedef uint32_t union unsigned void while";
const CPP = `${C} auto catch class constexpr delete explicit namespace new noexcept nullptr operator private public template this throw try typename using virtual`;
const GO =
  "bool break case chan const continue default defer else error false float64 for func go if import int interface map nil package range return select string struct switch true type var";
const SWIFT =
  "as break case catch class default defer do else enum extension false for func guard if import in init let nil protocol return self static struct switch throw throws true try var while";
/** Of digital Verilog, SystemVerilog and Verilog-A. */
const VERILOG =
  "always always_comb always_ff always_latch analog assign automatic begin bit branch break byte case connect connectmodule connectrules continue default do electrical else end endcase endconnectrules endfunction endinterface endmodule endpackage endtask enum exclude final for foreach from function generate genvar if import inf initial inout input inside int integer interface localparam logic longint modport module negedge or output package packed parameter posedge priority real reg repeat return shortint signed struct task typedef union unique unique0 void while wire";

const SLASHES = /\/\/[^\n]*|\/\*[\s\S]*?\*\//;
const HASH = /#[^\n]*/;
const NOTHING = /(?!)/;

const LANGUAGES: Record<string, Language> = {
  rust: { comment: SLASHES, keywords: RUST },
  js: { comment: SLASHES, keywords: SCRIPT },
  ts: { comment: SLASHES, keywords: SCRIPT },
  c: { comment: SLASHES, keywords: C },
  cpp: { comment: SLASHES, keywords: CPP },
  go: { comment: SLASHES, keywords: GO },
  swift: { comment: SLASHES, keywords: SWIFT },
  cmake: { comment: HASH, keywords: "CONFIG PATHS PRIVATE REQUIRED" },
  python: { comment: HASH, keywords: PYTHON },
  verilog: { comment: SLASHES, keywords: VERILOG },
  ibis: { comment: /\|[^\n]*/, keywords: /\[[A-Za-z][^\]\n]*\]/ },
  toml: { comment: HASH, keywords: "true false" },
  json: { comment: NOTHING, keywords: "true false null" },
  nginx: { comment: HASH, keywords: "" },
  html: { comment: /<!--[\s\S]*?-->/, keywords: "" },
};

/** What a shell shows: commands, and what programs answer. */
const SHELLS = new Set(["sh", "text", ""]);

export const isShell = (language: string): boolean => SHELLS.has(language);

const span = (name: string, text: string) => `<span class="${name}">${escape(text)}</span>`;

/** A netlist, line by line as the page shows it. `isWhole` tells whether it starts with a title. */
export function netlistHtml(text: string, isWhole: boolean): string {
  return deckTokens(text, isWhole)
    .map((tokens) => {
      const parts = tokens.map(({ kind, text }) => (kind ? span(`deck-${kind}`, text) : escape(text)));
      return `<span class="deck-line">${parts.join("")}\n</span>`;
    })
    .join("");
}

/** Comments of a shell, and nothing else. */
const shellHtml = (text: string) =>
  escape(text).replace(/(^|\s)(#(?!\[).*)$/gm, '$1<span class="shell-comment">$2</span>');

const wordsPattern = (words: string) => (words === "" ? "(?!)" : `\\b(?:${words.replaceAll(" ", "|")})\\b`);

export function codeHtml(text: string, language: string): string {
  if (isShell(language)) return language === "sh" ? shellHtml(text) : escape(text);
  const known = LANGUAGES[language];
  if (!known) throw new Error(`there are no colours for \`${language}\`: add it to scripts/docs/highlight.ts`);
  const word = known.keywords instanceof RegExp ? known.keywords.source : wordsPattern(known.keywords);
  const pattern = new RegExp(
    [
      `(?<comment>${known.comment.source})`,
      `(?<string>"(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\\\n]){2,}'|'(?:\\\\.|[^'\\\\])')`,
      `(?<keyword>${word})`,
      "(?<number>\\b\\d[\\d_]*(?:\\.\\d+)?(?:e[+-]?\\d+)?\\w*)",
    ].join("|"),
    "g",
  );
  let html = "";
  let end = 0;
  for (const match of text.matchAll(pattern)) {
    const [kind = ""] = Object.entries(match.groups ?? {}).find(([, value]) => value !== undefined) ?? [];
    html += escape(text.slice(end, match.index)) + span(`code-${kind}`, match[0]);
    end = match.index + match[0].length;
  }
  return html + escape(text.slice(end));
}
