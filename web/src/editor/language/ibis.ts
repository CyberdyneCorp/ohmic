/** IBIS files with the pins of chips, which a buffer `B` names with `file=`. */

import { StreamLanguage } from "@codemirror/language";
import type { Tag } from "@lezer/highlight";
import { isVerilog } from "./verilog";

export const isIbis = (file: string | null): boolean => /\.ibs$/i.test(file ?? "");

/** Whether a file is a part of the netlist. In others nothing is a statement. */
export const isNetlist = (file: string | null): boolean => !isVerilog(file) && !isIbis(file);

/** Colours alone: the simulator tells about mistakes. `tags` are those of the netlist. */
export const ibisLanguage = (tags: Record<string, Tag>) =>
  StreamLanguage.define({
    name: "ibis",
    tokenTable: tags,
    languageData: { commentTokens: { line: "|" } },
    token(stream) {
      if (stream.eatSpace()) return null;
      // `[Comment Char]` can choose another character, which hardly any file does.
      if (stream.match("|")) {
        stream.skipToEnd();
        return "comment";
      }
      if (stream.sol() && stream.match(/^\[[^\]]*\]?/)) return "command";
      if (stream.match(/^NA(?![\w.])/i)) return "constant";
      // A voltage over a time, as in `1.2/0.5n`, is two numbers.
      if (stream.match(/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?[a-z]*(?![\w-])/i)) return "number";
      if (stream.match(/^[^\s=|/]+/)) return "name";
      stream.next();
      return "operator";
    },
  });
