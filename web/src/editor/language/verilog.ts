/** Files in Verilog-A, Verilog-AMS and digital Verilog, beside the netlist that reads them with `.hdl`. */

import { StreamLanguage, type StringStream } from "@codemirror/language";
import type { Tag } from "@lezer/highlight";

/** Whether a file is in one of these languages by its name. Nothing in it is a statement of a netlist. */
export const isVerilog = (file: string | null): boolean => /\.(v|va|vams)$/i.test(file ?? "");

/** The language of such a file. The simulator looks at the ending as well. */
export const kindOf = (file: string | null): Kind =>
  /\.v$/i.test(file ?? "") ? "digital" : /\.vams$/i.test(file ?? "") ? "mixed" : "analog";

const SHARED =
  "begin case default else end endcase endfunction endmodule for function if inout input integer localparam module " +
  "output parameter repeat while";
const ANALOG = "aliasparam analog branch electrical exclude from ground inf or real string";
const DIGITAL =
  "always and assign automatic buf bufif0 bufif1 casex casez cmos deassign defparam disable edge endgenerate " +
  "endprimitive endspecify endtable endtask event force forever fork generate genvar highz0 highz1 ifnone initial " +
  "join large medium nand negedge nmos nor not notif0 notif1 or pmos posedge primitive pull0 pull1 pulldown pullup " +
  "rcmos real realtime reg release rnmos rpmos rtran rtranif0 rtranif1 scalared signed small specify specparam " +
  "strong0 strong1 supply0 supply1 table task time tran tranif0 tranif1 tri tri0 tri1 triand trior trireg unsigned " +
  "uwire vectored wait wand weak0 weak1 wire wor wreal xnor xor";

const MIXED =
  "connect connectmodule connectrules continuous discipline discrete domain endconnectrules enddiscipline endnature " +
  "flow logic merged nature nettype potential resolveto split";

const words = (...lists: string[]) => new Set(lists.join(" ").split(" "));
const KEYWORDS = {
  analog: words(SHARED, ANALOG),
  digital: words(SHARED, DIGITAL),
  mixed: words(SHARED, ANALOG, DIGITAL, MIXED),
};
export type Kind = keyof typeof KEYWORDS;

function word(stream: StringStream, kind: Kind): string | null {
  // A size may stand before, as in 4'b10xz. It is a number of its own.
  if (kind !== "analog" && stream.match(/^'s?[bodh]\s*[\da-fxz?_]+/i)) return "number";
  if (kind === "digital" && stream.match(/^\d[\d_]*(\.\d+)?/)) return "number";
  if (stream.match(/^\d+(\.\d+)?(e[+-]?\d+|[TGMKkmunpfa])?/i)) return "number";
  if (stream.match(/^"([^"\\]|\\.)*"?/)) return "string";
  if (stream.match(/^[`$][a-z_]\w*/i)) return "command";
  if (stream.match(/^[a-z_]\w*/i)) return KEYWORDS[kind].has(stream.current()) ? "keyword" : "name";
  stream.next();
  return null;
}

/** Colours alone: the compiler tells about mistakes. `tags` are those of the netlist. */
export const verilogLanguage = (tags: Record<string, Tag>, kind: Kind) =>
  StreamLanguage.define<{ inComment: boolean }>({
    name: { analog: "verilog-a", digital: "verilog", mixed: "verilog-ams" }[kind],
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
      return word(stream, kind);
    },
  });
