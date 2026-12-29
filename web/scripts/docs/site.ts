/** All pages of the documentation: which there are, in which order, and where their links lead. */

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { lexer, type Tokens } from "marked";
import { BASE, pageAddress, REPOSITORY, root, SITE } from "./address.ts";
import { type Content, render } from "./markdown.ts";
import { referenceSources } from "./reference.ts";

export interface Page {
  /** Such as `guide/netlist`, and empty for the first page. */
  path: string;
  /** The Markdown file from the root of the repository. It does not exist for a `generated` page. */
  source: string;
  generated: boolean;
  /** The name in the navigation. */
  short: string;
  content: Content;
}

export interface Part {
  name: string;
  pages: Page[];
}

export interface Site {
  home: Page;
  parts: Part[];
  /** The home page and those of all parts, in the order of reading. */
  pages: Page[];
  /** Links that lead nowhere, and files that no page links to. */
  problems: string[];
}

/** A page before its text is read. */
interface Source {
  path: string;
  source: string;
  short: string;
  /** Only for generated pages. */
  markdown?: string;
}

const read = (path: string) => readFileSync(join(root, path), "utf8");

/** Files of the folder `docs` itself that are pages too. */
const PROJECT: [file: string, short: string][] = [
  ["performance.md", "Performance"],
  ["gpu.md", "GPU"],
  ["ngspice-examples.md", "The examples of ngspice"],
  ["ngspice-manual.md", "The manual of ngspice"],
  ["plan.md", "Plan and roadmap"],
];

/** The links that start the items of the lists in a text: the README of a part lists its pages like that. */
export function listedLinks(markdown: string): { href: string; text: string }[] {
  const items = lexer(markdown).flatMap((token) => (token.type === "list" ? (token as Tokens.List).items : []));
  return items.flatMap(({ tokens }) => {
    const [line] = tokens.filter(({ type }) => type === "text" || type === "paragraph") as Tokens.Text[];
    const first = line?.tokens?.[0];
    return first?.type === "link" ? [{ href: String(first["href"]), text: String(first["text"]) }] : [];
  });
}

const overview = (folder: string): Source => ({ path: folder, source: `docs/${folder}/README.md`, short: "Overview" });

/** The pages that the lists in a text name, by links relative to a folder. */
function listedPages(folder: string, markdown: string, generated: Source[] = []): Source[] {
  return listedLinks(markdown).flatMap(({ href, text }): Source[] => {
    const page = generated.find(({ path }) => href === `${SITE}docs/${path}/`);
    if (page) return [{ ...page, short: text }];
    if (!/^([\w-]+\/)?[\w-]+\.md$/.test(href)) return [];
    return [{ path: `${folder}/${href.slice(0, -3)}`, source: `docs/${folder}/${href}`, short: text }];
  });
}

/** The pages of a folder: its README, and what the lists in it name. */
function folder(name: string, generated: Source[] = []): Source[] {
  return [overview(name), ...listedPages(name, read(`docs/${name}/README.md`), generated)];
}

/** The courses of the tutorial: each heading of its README with a list of lessons below it. */
function courses(): { name: string; pages: Source[] }[] {
  const [, ...chapters] = read("docs/tutorial/README.md").split(/^## /m);
  const found = chapters
    .map((text) => ({ name: text.split("\n", 1)[0] ?? "", pages: listedPages("tutorial", text) }))
    .filter(({ pages }) => pages.length > 0);
  found[0]?.pages.unshift(overview("tutorial"));
  return found;
}

/** The crates of the workspace that have documentation: all but the command line program. */
export function crates(): { name: string; about: string }[] {
  return readdirSync(join(root, "crates"))
    .filter((name) => name !== "ohmic-cli" && existsSync(join(root, "crates", name, "Cargo.toml")))
    .sort()
    .map((name) => ({
      name,
      about: /^description = "(.*)"$/m.exec(read(`crates/${name}/Cargo.toml`))?.[1] ?? "",
    }));
}

/** What a program meets first: what to do, and the item of the API, as crate and path. */
const FIRST: [aim: string, name: string, crate: string, file: string][] = [
  ["Load and run a netlist", "Session", "ohmic_session", "struct.Session.html"],
  ["Choose analyses, threads and progress of a run", "BatchSettings", "ohmic_session", "struct.BatchSettings.html"],
  ["Take the results of one analysis", "AnalysisOutcome", "ohmic_session", "struct.AnalysisOutcome.html"],
  ["Read a waveform by its name", "Signal", "ohmic_results", "signal/struct.Signal.html"],
  ["Know what a table holds", "Table", "ohmic_results", "struct.Table.html"],
  ["Tell the reasons of a failure apart", "SimError", "ohmic_base", "error/enum.SimError.html"],
  ["Stop a simulation", "CancelToken", "ohmic_base", "error/struct.CancelToken.html"],
  ["Write a device model", "DeviceModel", "ohmic_device", "model/trait.DeviceModel.html"],
];

/** The list of crates, which `scripts/api.ts` documents. It checks the links, too. */
function apiPage(): Source {
  const items = FIRST.map(([aim, name, crate, file]) => `| ${aim} | [\`${name}\`](${SITE}api/${crate}/${file}) |`);
  const rows = crates().map(
    ({ name, about }) => `| [\`${name}\`](${SITE}api/${name.replaceAll("-", "_")}/index.html) | ${about} |`,
  );
  const markdown = [
    "# API of the crates",
    "Every public type and function, made by `cargo doc` from the source of this version. Start with " +
      `[\`ohmic-session\`](${SITE}api/ohmic_session/index.html): the other crates serve it. The [pages about the library](README.md) explain how the parts work together.`,
    "## What you meet first",
    ["| To | See |", "| --- | --- |", ...items].join("\n"),
    "## All crates",
    ["| Crate | Holds |", "| --- | --- |", ...rows].join("\n"),
  ];
  return { path: "library/api", source: "docs/library/api.md", short: "API", markdown: markdown.join("\n\n") };
}

async function sources(): Promise<{ name: string; pages: Source[] }[]> {
  const reference = (await referenceSources()).map(({ name, short, markdown }) => ({
    path: name === "" ? "reference" : `reference/${name}`,
    source: `docs/reference/${name || "README"}.md`,
    ...{ short, markdown },
  }));
  const project = PROJECT.map(([file, short]) => ({
    path: file.slice(0, -3),
    source: `docs/${file}`,
    short,
  }));
  return [
    ...courses(),
    { name: "Guide", pages: folder("guide") },
    { name: "Reference", pages: reference },
    { name: "Library", pages: folder("library", [apiPage()]) },
    { name: "Project", pages: project },
  ];
}

/** Follows the links of one page, and remembers those that lead to other pages. */
class Links {
  readonly #paths: Map<string, string>;
  /** From a page to a page, checked once all are read. */
  readonly #found: { from: string; path: string; anchor: string; href: string }[] = [];
  readonly problems: string[] = [];

  constructor(all: Source[]) {
    this.#paths = new Map(all.map(({ source, path }) => [source, path]));
  }

  /** The address for a link in the file `from`. */
  follow(from: string, href: string): string {
    if (href.startsWith(SITE)) return this.#own(from, href);
    if (/^(https?|mailto):/.test(href)) return href;
    const [file = "", anchor = ""] = href.split("#", 2);
    const target = file === "" ? from : normalize(join(dirname(from), file)).replace(/\/$/, "");
    const path = this.#paths.get(target) ?? this.#paths.get(`${target}/README.md`);
    if (path !== undefined) {
      this.#found.push({ from, path, anchor, href });
      if (file === "") return href;
      return pageAddress(path) + (anchor && `#${anchor}`);
    }
    if (target.startsWith("..") || !existsSync(join(root, target))) {
      this.problems.push(`${from}: ${href} does not exist`);
      return href;
    }
    const kind = statSync(join(root, target)).isDirectory() ? "tree" : "blob";
    return `${REPOSITORY}/${kind}/main/${target}${anchor && `#${anchor}`}`;
  }

  #own(from: string, href: string): string {
    const address = href.slice(SITE.length);
    const [, path = "", anchor = ""] = /^docs\/(?:(.+?)\/)?(?:#(.+))?$/.exec(address) ?? [];
    if (address.startsWith("docs")) this.#found.push({ from, path, anchor, href });
    return BASE + address;
  }

  check(pages: Page[]): void {
    const anchors = new Map(
      pages.map(({ path, content }) => [path, new Set(content.headings.map(({ anchor }) => anchor))]),
    );
    for (const { from, path, anchor, href } of this.#found) {
      const known = anchors.get(path);
      if (!known) this.problems.push(`${from}: ${href} is no page`);
      else if (anchor !== "" && !known.has(anchor)) this.problems.push(`${from}: ${href} has no such heading`);
    }
  }
}

async function readPage(source: Source, links: Links): Promise<Page> {
  const { path, short, markdown } = source;
  const from = source.source;
  try {
    const content = await render(markdown ?? read(from), {
      link: (href) => links.follow(from, href),
      picture: (href) => read(join(dirname(from), href)),
      runs: from.startsWith("docs/tutorial/"),
    });
    return { path, short, source: from, generated: markdown !== undefined, content };
  } catch (error) {
    throw new Error(`${from}: ${error instanceof Error ? error.message : error}`);
  }
}

/** Markdown files in the folder of a part that its README does not name. */
function forgotten(pages: Page[]): string[] {
  const known = new Set(pages.map(({ source }) => source));
  return ["tutorial", "guide", "library"].flatMap((name) =>
    readdirSync(join(root, "docs", name), { recursive: true })
      .map(String)
      .filter((file) => file.endsWith(".md") && !known.has(`docs/${name}/${file}`))
      .map((file) => `docs/${name}/README.md does not list ${file}`),
  );
}

export async function buildSite(): Promise<Site> {
  const first: Source = { path: "", source: "docs/index.md", short: "Start" };
  const groups = await sources();
  const links = new Links([first, ...groups.flatMap(({ pages }) => pages)]);
  const home = await readPage(first, links);
  const parts = await Promise.all(
    groups.map(async ({ name, pages }) => ({
      name,
      pages: await Promise.all(pages.map((page) => readPage(page, links))),
    })),
  );
  const pages = [home, ...parts.flatMap(({ pages }) => pages)];
  links.check(pages);
  return { home, parts, pages, problems: [...links.problems, ...forgotten(pages)] };
}
