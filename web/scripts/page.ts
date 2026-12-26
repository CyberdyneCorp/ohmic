/**
 * Puts the page together from the files of `src/site/page`. A comment such as
 * `<!-- @include path -->` is replaced by what the command makes of a file.
 * Paths start at the folder `web`, or at the root of the repository.
 */

import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { histogram } from "./histogram.ts";
import { speedRows } from "./speed.ts";

const web = dirname(dirname(fileURLToPath(import.meta.url)));

const DIRECTIVE = /<!-- @(\w+) (\S+)(?: from=(\S+))? -->/g;

const COMMANDS: Record<string, (text: string) => string> = {
  include: (text) => assemble(text.trimEnd()),
  text: (text) => escape(text.trimEnd()),
  transcript: (text) => escape(text.trimEnd()).replace(/^\$ .*(?:\\\n.*)*$/gm, "<b>$&</b>"),
  histogram,
  speed: speedRows,
};

export function escape(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function read(path: string): string {
  const file = [join(web, path), join(web, "..", path)].find(existsSync);
  if (!file) throw new Error(`the page needs ${path}, which does not exist`);
  return readFileSync(file, "utf8");
}

/** Leaves out what stands between the title of a netlist and the first line that starts with `start`. */
function after(text: string, start: string | undefined): string {
  if (start === undefined) return text;
  const lines = text.split("\n");
  return [lines[0], ...lines.slice(lines.findIndex((line) => line.startsWith(start)))].join("\n");
}

export function assemble(html: string): string {
  return html.replace(DIRECTIVE, (_all, command: string, path: string, start?: string) => {
    const make = COMMANDS[command];
    if (!make) throw new Error(`the page has an unknown command @${command}`);
    return make(after(read(path), start));
  });
}

export function pagePlugin(): Plugin {
  return {
    name: "ohmic-page",
    transformIndexHtml: { order: "pre", handler: assemble },
    handleHotUpdate({ file, server }) {
      if (/\/(site\/page|site\/records|docs)\//.test(file)) server.ws.send({ type: "full-reload" });
    },
  };
}
