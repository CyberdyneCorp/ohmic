/** Files with models in Verilog-A, beside the netlist that reads them with `.hdl`. */

import { StreamLanguage, type StringStream } from "@codemirror/language";
import type { Tag } from "@lezer/highlight";

/** Whether a file is Verilog-A by its name. Nothing in it is a statement of a netlist. */
export const isVerilog = (file: string | null): boolean => /\.(va|vams)$/i.test(file ?? "");

const KEYWORDS = new Set(
  (
    "aliasparam analog begin branch case default electrical else end endcase endfunction endmodule exclude for from " +
    "function ground if inf inout input integer localparam module output parameter real repeat string while"
  ).split(" "),
);

function word(stream: StringStream): string | null {
  if (stream.match(/^\d+(\.\d+)?(e[+-]?\d+|[TGMKkmunpfa])?/i)) return "number";
  if (stream.match(/^"([^"\\]|\\.)*"?/)) return "string";
  if (stream.match(/^[`$][a-z_]\w*/i)) return "command";
  if (stream.match(/^[a-z_]\w*/i)) return KEYWORDS.has(stream.current()) ? "keyword" : "name";
  stream.next();
  return null;
}

/** Colours alone: the compiler tells about mistakes. `tags` are those of the netlist. */
export const verilogLanguage = (tags: Record<string, Tag>) =>
  StreamLanguage.define<{ inComment: boolean }>({
    name: "verilog-a",
    tokenTable: tags,
    languageData: { commentTokens: { line: "//", block: { open: "/*", close: "*/" } } },
    startState: () => ({ inComment: false }),
    token(stream, state) {
      if (state.inComment || stream.match("/*")) {
        state.inComment = !stream.match(/^.*?\*\//);
        if (state.inComment) stream.skipToEnd();
        return "comment";
      }
      if (stream.eatSpace()) return null;
      if (stream.match("//")) {
        stream.skipToEnd();
        return "comment";
      }
      return word(stream);
    },
  });
