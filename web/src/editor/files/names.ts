/** Names of files that `.include`, `.hdl`, `.parasitics` and `.lib` can use, and `file=` of a buffer. */

import type { NetlistDocument } from "../../contracts";
import { readLines, type Word, words } from "../language/lines";
import { isNetlist } from "../language/ibis";

/** What the simulator calls the netlist itself. */
const RESERVED = "netlist.cir";

/** Why a file cannot have this name, or `null`. The rules are those of `plain_path`. */
export function nameProblem(name: string, taken: string[]): string | null {
  if (name.trim() === "") return "Type a name, such as models.lib.";
  if (/[\\:"]|\p{Cc}/u.test(name)) return 'A name cannot contain \\, : or ".';
  if (name.startsWith("/")) return "The name must be a relative path.";
  const parts = name.split("/");
  if (parts.includes("..")) return "A name cannot contain ..";
  if (parts.some((part) => part === "" || part === ".")) return "A folder in this path has no name.";
  if (name === RESERVED) return `${RESERVED} is the main file.`;
  return taken.includes(name) ? "There is a file with this name already." : null;
}

/** The files that the document asks for but does not have. */
export function missingFiles({ text, files }: NetlistDocument): string[] {
  const sources: [string, boolean][] = [
    [text, true],
    ...Object.entries(files)
      .filter(([name]) => isNetlist(name))
      .map(([, content]): [string, boolean] => [content, false]),
  ];
  const wanted = sources.flatMap(([content, hasTitle]) => includedNames(content, hasTitle));
  return [...new Set(wanted)].filter((name) => !Object.hasOwn(files, name));
}

function includedNames(text: string, hasTitle: boolean): string[] {
  return readLines(text, hasTitle).statements.flatMap(({ keyword, text }) => {
    const least = { ".include": 2, ".inc": 2, ".incl": 2, ".hdl": 2, ".parasitics": 2, ".lib": 3 }[keyword];
    // `words` gives names in lower case, but the case of a file matters.
    const parts = words(text).filter(({ kind }) => kind !== "symbol");
    const path = keyword.startsWith("b") ? chipOf(parts) : parts[1];
    if (!path || (path === parts[1] && (!least || parts.length < least))) return [];
    return [text.slice(path.from, path.to).replace(/^["']|["']$/g, "").replace(/^(\.\/)+/, "")];
  });
}

/** The IBIS file of a buffer. A source with an expression has none. */
function chipOf(parts: Word[]): Word | undefined {
  const isSource = parts.some(({ kind, text }) => kind === "word" && (text === "v" || text === "i"));
  const at = parts.findIndex(({ kind, text }) => kind === "word" && text === "file");
  return isSource || at < 2 ? undefined : parts[at + 1];
}

const NETLIST_NAME = /\.(cir|ckt|net|sp|spi|spice|deck)$/i;

export interface OpenedFile {
  name: string;
  text: string;
}

/**
 * Sorts opened files into a document. One that an `.include` waits for gets the
 * path that is written there. Else a netlist replaces the main file, and
 * anything else becomes another tab.
 */
export function placeFiles(opened: OpenedFile[], current: NetlistDocument): NetlistDocument {
  const isAwaited = ({ name }: OpenedFile) => awaitedPath(name, missingFiles(current)) !== undefined;
  const main = opened.find((file) => NETLIST_NAME.test(file.name) && !isAwaited(file));
  let document = main ? { text: main.text, files: {} } : current;
  for (const file of opened) {
    if (file === main) continue;
    const path = awaitedPath(file.name, missingFiles(document)) ?? file.name;
    document = { ...document, files: { ...document.files, [path]: file.text } };
  }
  return document;
}

function awaitedPath(name: string, missing: string[]): string | undefined {
  const base = (path: string) => path.split("/").at(-1)?.toLowerCase();
  return missing.find((path) => base(path) === base(name));
}

/** A name for saving: the title without what file systems do not like. */
export function fileNameFromTitle(text: string): string {
  const title = text.split("\n", 1)[0] ?? "";
  const plain = title.normalize("NFKD").toLowerCase().replace(/[^a-z0-9]+/g, "-");
  return `${plain.replace(/^-|-$/g, "").slice(0, 60) || "netlist"}.cir`;
}
