/** Turns one Markdown file into the text of a page, its headings, and what the search knows about it. */

import { Marked, type Token, type Tokens } from "marked";
import { slugger } from "../../src/docs/slug.ts";
import { packCircuit } from "../../src/site/simulator/link.ts";
import { escape } from "../html.ts";
import { BASE } from "./address.ts";
import { type Files, fileName, filesFor, readFiles } from "./files.ts";
import { codeHtml, isShell, netlistHtml } from "./highlight.ts";
import { noteHtml, readNote } from "./notes.ts";

export interface Heading {
  depth: number;
  text: string;
  anchor: string;
}

/** The text below one heading, for the search. */
export interface Section {
  /** Empty for the text above the first heading that is not the title. */
  heading: string;
  anchor: string;
  text: string;
}

export interface Content {
  title: string;
  html: string;
  headings: Heading[];
  sections: Section[];
  /** The first paragraph. */
  summary: string;
}

/** Knows where links lead, and reads pictures. */
export interface Surroundings {
  /** The address for the `href` of a link, or an error if it leads nowhere. */
  link(href: string): string;
  /** The text of an SVG file beside the page. */
  picture(href: string): string;
  /** Whether the netlists run by themselves, as in the lessons. */
  runs?: boolean;
}

/** Marks a whole netlist that runs. GitHub only looks at the first word. */
export const DECK = "spice deck";
/** Marks what the program prints for the netlist above. */
export const OUTPUT = "text output";

/** Whether the page can run a netlist with these files: scripts need the program, and models their file. */
export function runsHere(netlist: string, files: Files): boolean {
  if (/^\s*\.control\b/im.test(netlist)) return false;
  const models = [...netlist.matchAll(/^\s*\.hdl\s+"?([^"\s]+)/gim)];
  return models.every(([, name = ""]) => name in files);
}

/** A token as text without marks. */
export function plain(token: Token): string {
  if (token.type === "html") return "";
  if (token.type === "br" || token.type === "space") return " ";
  if (token.type === "table") {
    const { header, rows } = token as Tokens.Table;
    return [header, ...rows].map((row) => row.map(({ tokens }) => plainAll(tokens)).join(" ")).join(" ");
  }
  if (token.type === "list") return (token as Tokens.List).items.map((item) => plainAll(item.tokens)).join(" ");
  const parts = "tokens" in token ? token.tokens : undefined;
  if (parts) return plainAll(parts);
  return "text" in token ? String(token.text) : "";
}

const plainAll = (tokens: Token[]): string => tokens.map(plain).join("");

const tidy = (text: string) => text.replace(/\s+/g, " ").trim();

function readSections(tokens: Token[], headings: Heading[]): Section[] {
  const sections: Section[] = [{ heading: "", anchor: "", text: "" }];
  const [, ...below] = headings;
  for (const token of tokens) {
    if (token.type === "heading" && token["depth"] > 1) {
      const heading = below.shift();
      if (heading) sections.push({ heading: heading.text, anchor: heading.anchor, text: "" });
    } else if (token.type !== "heading") {
      const section = sections.at(-1);
      if (section) section.text = tidy(`${section.text} ${plain(token)}`);
    }
  }
  return sections;
}

const NO_SCRIPTS = '<p class="circuit-note">Only the program on your computer runs this netlist, not this page.</p>';

/** What the page needs to know about a netlist. */
interface CircuitOptions {
  /** From 1. */
  number: number;
  /** The name of the drawing above that shows it, or an empty text. */
  drawing: string;
  /** Whether it runs by itself. */
  runs: boolean;
}

/** A netlist with a link to the simulator. `src/docs/circuit.ts` adds the buttons to run and change it. */
async function circuitHtml(text: string, all: Files, { number, drawing, runs }: CircuitOptions): Promise<string> {
  const files = filesFor(text, all);
  const title = escape(text.split("\n", 1)[0] ?? "");
  const netlist = `<pre class="deck" tabindex="0" aria-label="Netlist: ${title}"><code>${netlistHtml(text, true)}</code></pre>`;
  if (!runsHere(text, files)) return `<figure class="circuit" id="circuit-${number}">${netlist}<div class="circuit-bar">${NO_SCRIPTS}</div></figure>`;
  const circuit = await packCircuit({ kind: "netlist", netlist: { text: `${text}\n`, files } });
  if (circuit === null) throw new Error(`this netlist is too long for a link: ${title}`);
  const link = `<a class="button" href="${BASE}#/simulator?circuit=${circuit}">Open in the simulator</a>`;
  const about = `${runs ? " data-auto" : ""}${drawing && ` data-drawing="${drawing}"`}`;
  return `<figure class="circuit" id="circuit-${number}" data-circuit="${Object.keys(files).join(" ")}"${about}>${netlist}<div class="circuit-bar">${link}</div></figure>`;
}

/** A file that netlists of the page read. `src/docs/circuit.ts` adds the button to change it. */
function fileHtml(name: string, text: string, language: string): string {
  const code = language === "spice" ? netlistHtml(text, false) : codeHtml(text, language);
  return (
    `<figure class="circuit" data-file="${name}"><figcaption>${name}</figcaption>` +
    `<pre class="${language === "spice" ? "deck" : "code"}" tabindex="0" aria-label="File ${name}"><code>${code}</code></pre></figure>`
  );
}

function codeBlock(text: string, language: string): string {
  const file = fileName(language);
  if (file !== null) return fileHtml(file, text, language.split(" ", 1)[0] ?? "");
  if (language === "spice") {
    return `<pre class="deck" tabindex="0" aria-label="Lines of a netlist"><code>${netlistHtml(text, false)}</code></pre>`;
  }
  if (language === OUTPUT) {
    return `<pre class="shell output" tabindex="0" aria-label="Output of the program"><code>${escape(text)}</code></pre>`;
  }
  const [name, label] = isShell(language) ? ["shell", "Terminal"] : ["code", "Code"];
  return `<pre class="${name}" tabindex="0" aria-label="${label}"><code>${codeHtml(text, language)}</code></pre>`;
}

/** The name of a drawing, such as `divider` for `divider.svg`. */
const nameOf = (href: string): string => /([\w-]+)\.svg$/.exec(href)?.[1] ?? "";

/** Drawings go into the page itself, so that `currentColor` follows its colours. */
function drawing(svg: string, name: string, description: string): string {
  if (/<(script|foreignObject|style)\b|\son\w+=|href=/i.test(svg)) {
    throw new Error("a drawing must not have scripts, styles or links");
  }
  const label = `role="img" aria-label="${escape(description)}"`;
  return svg.slice(svg.indexOf("<svg")).trim().replace("<svg", `<svg class="drawing" data-name="${name}" ${label}`);
}

const COMMENT = /<!--([\s\S]*?)-->/g;

/** Other comments than notes vanish. A part that opens on demand, such as an answer, is the only HTML that a text may have. */
function htmlOf(text: string, above: number): string {
  const [, summary] = /^<details>\s*<summary>([^<>]+)<\/summary>\s*$/.exec(text) ?? [];
  if (summary !== undefined) return `<details class="fold"><summary>${summary}</summary>\n`;
  if (/^<\/details>\s*$/.test(text)) return "</details>\n";
  if (/^\s*(<!--[\s\S]*?-->\s*)+$/.test(text)) {
    const notes = [...text.matchAll(COMMENT)].map(([, comment = ""]) => readNote(comment));
    return notes.map((note) => (note ? noteHtml(note, above) : "")).join("");
  }
  throw new Error(`HTML in Markdown is not supported: ${text.trim()}`);
}

function checkFolds(html: string): void {
  const count = (tag: string) => html.split(tag).length;
  if (count("<details") !== count("</details>")) throw new Error("a <details> is not closed");
}

/** No line ends between a number and its unit. */
const keepUnits = (text: string): string =>
  text.replace(/(\d) (?=(?:[fpnuµmkMG]?(?:V|A|Ω|s|Hz|F|H|W)|dB|%)(?!\p{L}))/gu, "$1\u00a0");

export async function render(markdown: string, surroundings: Surroundings): Promise<Content> {
  const anchor = slugger();
  const headings: Heading[] = [];
  const files = readFiles(markdown);
  const circuits: string[] = [];
  let above = 0;
  let tables = 0;
  const parser = new Marked({ gfm: true });
  const tokens = parser.lexer(markdown);
  const decks: Promise<string>[] = [];
  let shown = "";
  parser.walkTokens(tokens, (token) => {
    if (token.type === "text" && !token["tokens"]) token["text"] = keepUnits(token["text"]);
    if (token.type === "image") shown = nameOf(token["href"]);
    if (token.type !== "code" || token["lang"] !== DECK) return;
    const options = { number: decks.length + 1, drawing: shown, runs: surroundings.runs ?? false };
    decks.push(circuitHtml(token["text"], files, options));
    shown = "";
  });
  circuits.push(...(await Promise.all(decks)));
  parser.use({
    renderer: {
      heading({ tokens, depth }) {
        const text = tidy(plainAll(tokens));
        const id = anchor(text);
        headings.push({ depth, text, anchor: id });
        return `<h${depth} id="${id}">${this.parser.parseInline(tokens)}</h${depth}>\n`;
      },
      code({ text, lang = "" }) {
        return lang === DECK ? (circuits[above++] ?? "") : codeBlock(text, lang);
      },
      table({ header, rows }) {
        const cell = ({ tokens, align }: Tokens.TableCell, tag: string, scope = "") => {
          const side = align === "right" || align === "center" ? ` class="${align}"` : "";
          return `<${tag}${scope}${side}>${this.parser.parseInline(tokens)}</${tag}>`;
        };
        const head = header.map((one) => (one.text === "" ? "<td></td>" : cell(one, "th", ' scope="col"'))).join("");
        const body = rows.map(([name, ...others]) => {
          const values = others.map((one) => cell(one, "td")).join("");
          return `<tr>${name ? cell(name, "th", ' scope="row"') : ""}${values}</tr>`;
        });
        tables += 1;
        const label = escape(`Table ${tables}: ${headings.at(-1)?.text ?? ""}`);
        return (
          `<div class="table-scroll" tabindex="0" role="region" aria-label="${label}"><table>` +
          `<thead><tr>${head}</tr></thead><tbody>${body.join("\n")}</tbody></table></div>\n`
        );
      },
      link({ href, tokens }) {
        return `<a href="${escape(surroundings.link(href))}">${this.parser.parseInline(tokens)}</a>`;
      },
      image({ href, text }) {
        return drawing(surroundings.picture(href), nameOf(href), text);
      },
      html({ text }) {
        return htmlOf(text, above);
      },
    },
  });
  const html = parser.parser(tokens);
  checkFolds(html);
  const first = tokens.find(({ type }) => type === "paragraph");
  return {
    title: headings[0]?.text ?? "",
    html,
    headings,
    sections: readSections(tokens, headings),
    summary: first ? tidy(plain(first)) : "",
  };
}
