/**
 * Changes of a circuit that the text of a lesson asks for, such as `with R2 out 0 2k`.
 * They stand in comments of the Markdown. The tests run them, and the page has a button for each.
 *
 * - `with R1 in out 2k ; C1 out 0 1u`: these lines in place of those that start like them
 * - `without C2`: no such line
 * - `adding .temp 85`: one more line before `.end`
 * - `in counter.v: q + 1 -> q + 2`: other text in a file, where the old one stands once
 *
 * Several are joined by `and`.
 */

export interface Circuit {
  text: string;
  /** The files that the netlist reads, by name. */
  files: Readonly<Record<string, string>>;
}

const JOINT = / and (?=(?:with|without|adding|in [\w-]+\.\w+:) )/;
const FIRST = /(?:^| )(?=(?:with|without|adding|in [\w-]+\.\w+:) )/;

/** Splits `op v(out) with R1 in out 2k` into what to look at and the change, which may be empty. */
export function splitQuery(text: string): { query: string; change: string } {
  const at = FIRST.exec(text);
  return at ? { query: text.slice(0, at.index).trim(), change: text.slice(at.index).trim() } : { query: text, change: "" };
}

/** The circuit with a change. It throws if the change does not fit. */
export function changed(circuit: Circuit, change: string): Circuit {
  return change === "" ? circuit : change.split(JOINT).reduce(changedOnce, circuit);
}

function changedOnce({ text, files }: Circuit, change: string): Circuit {
  const [, how = "", what = ""] = /^(with|without|adding) (.+)$/.exec(change) ?? [];
  if (how !== "") return { text: changedText(text, how, what.split(" ; ")), files };
  const [, name = "", list = ""] = /^in ([\w-]+\.\w+): (.+)$/.exec(change) ?? [];
  const file = files[name];
  if (file === undefined) throw new Error(`the circuit reads no file for \`${change}\``);
  return { text, files: { ...files, [name]: list.split(" ; ").reduce(rewritten, file) } };
}

function changedText(text: string, how: string, lines: string[]): string {
  if (how === "adding") return text.replace(/^\.end$/m, () => `${lines.join("\n")}\n.end`);
  const by = (statement: string) => (how === "with" ? `${statement}\n` : "");
  return lines.reduce((text, line) => replacing(text, line, by(line)), text);
}

/** Replaces the line that starts with the same word, or the same two or three if several do. */
function replacing(netlist: string, statement: string, by: string): string {
  const words = statement.toLowerCase().split(/[\s=]+/);
  // A line that begins with a plus belongs to the one above.
  const lines = netlist.split(/(?<=\n)(?!\+)/);
  const starting = (count: number) =>
    lines.filter((line) => {
      const own = line.toLowerCase().split(/[\s=]+/);
      return words.slice(0, count).every((word, index) => own[index] === word);
    });
  const found = [1, 2, 3].map(starting).find((lines) => lines.length === 1)?.[0];
  if (found === undefined) throw new Error(`no single line of the netlist starts like \`${statement}\``);
  return netlist.replace(found, () => by);
}

function rewritten(file: string, step: string): string {
  const [, from = "", to = ""] = /^(.+?) ->(?: (.+))?$/.exec(step) ?? [];
  if (from === "" || file.split(from).length !== 2) throw new Error(`\`${from || step}\` does not stand once in the file`);
  return file.replace(from, () => to);
}

/** The lines that are new in a text, and those that are gone. */
export function difference(before: string, after: string): { gone: string[]; added: string[] } {
  const [old, now] = [before, after].map((text) => text.split("\n").filter((line) => line.trim() !== "")) as [string[], string[]];
  return { gone: old.filter((line) => !now.includes(line)), added: now.filter((line) => !old.includes(line)) };
}
