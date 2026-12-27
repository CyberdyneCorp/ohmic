/** The `.param` statements below the sheet. */

import { lowerName } from "./case";

/** A parameter and the place of its value in the statements. */
export interface Param {
  /** In lower case. */
  name: string;
  /** Its value as typed. */
  text: string;
  start: number;
}

const VALUE = /([a-z_]\w*)(\s*=\s*)('[^']*'|"[^"]*"|\{[^}]*\}|[^\s,;]+)/gi;
/** What may follow a value: another parameter, a comment or the end. Else it is only the start of an expression, as in `2 * 3`. */
const BEHIND = /^(?:[ \t,]|\n[ \t]*\+)*(?:$|\n(?![ \t]*\+)|;|\$|\/\/|[a-z_]\w*(?:\([^()]*\))?\s*=)/i;
/** Inside of these, a name has another meaning, or its value may not count. */
const OPENS = /^\s*\.(subckt|if)\b/i;
const CLOSES = /^\s*\.(ends|endif)\b/i;

/** The end of the statement of a line, before a comment. */
function lengthOf(line: string): number {
  const at = line.search(/;|\s\$\s/);
  return at < 0 ? line.length : at;
}

/**
 * The parameters of the main circuit. One that is there twice or that `.step` changes is
 * left out: nobody could tell what a change of its text would do.
 */
export function paramsIn(directives: string): Param[] {
  const found: Param[] = [];
  let [start, depth, isParam] = [0, 0, false];
  for (const line of directives.split("\n")) {
    if (OPENS.test(line)) depth++;
    if (CLOSES.test(line)) depth--;
    if (!/^\s*[+*]/.test(line)) isParam = /^\s*\.param\b/i.test(line);
    if (isParam && depth === 0 && !/^\s*\*/.test(line)) {
      for (const match of line.slice(0, lengthOf(line)).matchAll(VALUE)) {
        const [, name = "", sign = "", text = ""] = match;
        const at = start + match.index + name.length + sign.length;
        if (BEHIND.test(directives.slice(at + text.length))) found.push({ name: lowerName(name), text, start: at });
      }
    }
    start += line.length + 1;
  }
  const stepped = steppedNames(directives);
  const isClear = ({ name }: Param) => found.filter((one) => one.name === name).length === 1 && !stepped.has(name);
  return found.filter(isClear);
}

function steppedNames(directives: string): Set<string> {
  const steps = directives.matchAll(/^\s*\.step\s+(?:(?:dec|oct|lin)\s+)?(?:param\s+)?(\w+)/gim);
  return new Set([...steps].map(([, name = ""]) => lowerName(name)));
}

/** The statements with another value for a parameter. */
export function withParam(directives: string, wanted: string, text: string): string {
  const param = paramsIn(directives).find(({ name }) => name === wanted);
  if (!param) return directives;
  return directives.slice(0, param.start) + text + directives.slice(param.start + param.text.length);
}
