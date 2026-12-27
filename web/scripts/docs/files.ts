/**
 * Files that netlists of a page read, such as models in Verilog-A. A block of code
 * that starts with ` ```verilog file=diode.va ` is such a file, and a netlist gets it
 * when it names it, or when another of its files does.
 */

export type Files = Readonly<Record<string, string>>;

const FENCE = /^```(\S+ file=\S+)\n([\s\S]*?)^```$/gm;

/** The name in what follows the marks of a block, such as `verilog file=diode.va`, or `null` for other blocks. */
export function fileName(language: string): string | null {
  const [, name] = /^\w+ file=(\S+)$/.exec(language) ?? [];
  if (name !== undefined && !/^[\w-]+\.\w+$/.test(name)) throw new Error(`\`${name}\` is no name for a file`);
  return name ?? null;
}

/** All files in the text of a page. */
export function readFiles(markdown: string): Files {
  const files: Record<string, string> = {};
  for (const [, language = "", text = ""] of markdown.matchAll(FENCE)) {
    const name = fileName(language) ?? "";
    if (name in files) throw new Error(`the page has two files called ${name}`);
    files[name] = text;
  }
  return files;
}

const names = (text: string, file: string): boolean =>
  new RegExp(`(?<![\\w.-])${file.replaceAll(".", "\\.")}(?![\\w-])`, "i").test(text);

/** Those of the files that a netlist reads. */
export function filesFor(netlist: string, files: Files): Files {
  const found = new Map<string, string>();
  const waiting = [netlist];
  for (let text = waiting.pop(); text !== undefined; text = waiting.pop()) {
    for (const [name, content] of Object.entries(files)) {
      if (found.has(name) || !names(text, name)) continue;
      found.set(name, content);
      waiting.push(content);
    }
  }
  return Object.fromEntries([...found].sort());
}
