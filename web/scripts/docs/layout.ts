/** The document around the text of a page. */

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { escape } from "../html.ts";
import { BASE, pageAddress, REPOSITORY, SITE, web } from "./address.ts";
import type { Heading } from "./markdown.ts";
import type { Page, Part, Site } from "./site.ts";

/** The policy of the main page holds for these pages too. */
function policy(): string {
  const page = readFileSync(join(web, "index.html"), "utf8");
  const [, content] = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(page) ?? [];
  if (!content) throw new Error("index.html has no Content-Security-Policy");
  return content;
}

const FONT = "/node_modules/@fontsource-variable/national-park/files/national-park-latin-wght-normal.woff2";

function head(page: Page): string {
  const { path, content } = page;
  const title = path === "" ? "Documentation – Ohmic" : `${escape(content.title)} – Ohmic`;
  const summary = escape(content.summary.length > 200 ? `${content.summary.slice(0, 199)}…` : content.summary);
  const address = `${SITE}docs/${path === "" ? "" : `${path}/`}`;
  return `<head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta http-equiv="Content-Security-Policy" content="${policy()}" />
    <title>${title}</title>
    <meta name="description" content="${summary}" />
    <link rel="canonical" href="${address}" />
    <meta property="og:type" content="article" />
    <meta property="og:site_name" content="Ohmic" />
    <meta property="og:title" content="${title}" />
    <meta property="og:description" content="${summary}" />
    <meta property="og:url" content="${address}" />
    <meta property="og:image" content="${SITE}preview.png" />
    <meta name="theme-color" content="#ebe7dc" media="(prefers-color-scheme: light)" />
    <meta name="theme-color" content="#1b1c19" media="(prefers-color-scheme: dark)" />
    <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
    <link rel="preload" as="font" type="font/woff2" crossorigin href="${FONT}" />
    <link rel="stylesheet" href="/src/styles/index.css" />
    <link rel="stylesheet" href="/src/docs/docs.css" />
    <script type="module" src="/src/docs/main.ts"></script>
  </head>`;
}

const bar = `<header class="bar">
        <a class="skip" href="#page">Skip to the content</a>
        <a class="bar-name" href="${BASE}">Ohmic</a>
        <a class="docs-home" href="${pageAddress("")}">Docs</a>
        <button class="button docs-search" type="button" data-search hidden>Search <kbd>/</kbd></button>
        <a href="${REPOSITORY}">GitHub</a>
        <a class="button button-run" href="${BASE}#/simulator">Open the simulator</a>
      </header>`;

function menu({ home, parts }: Site, current: Page): string {
  const link = (page: Page) => {
    const mark = page === current ? ' aria-current="page"' : "";
    return `<li><a href="${pageAddress(page.path)}"${mark}>${escape(page.short)}</a></li>`;
  };
  const part = ({ name, pages }: Part) => {
    const isOpen = pages.includes(current) || current === home;
    const links = pages.map(link).join("");
    return `<details${isOpen ? " open" : ""}><summary>${name}</summary><ul>${links}</ul></details>`;
  };
  return `<details class="docs-menu" data-fold="(max-width: 60rem)" open>
          <summary>All pages</summary>
          <nav aria-label="Documentation">${parts.map(part).join("\n")}</nav>
        </details>`;
}

function contents(headings: Heading[]): string {
  const shown = headings.filter(({ depth }) => depth === 2 || depth === 3);
  if (shown.length < 2) return "";
  const links = shown.map(
    ({ depth, text, anchor }) => `<li class="depth-${depth}"><a href="#${anchor}">${escape(text)}</a></li>`,
  );
  return `<details class="docs-contents" data-fold="(max-width: 80rem)" open>
          <summary>On this page</summary>
          <nav aria-label="On this page"><ul>${links.join("")}</ul></nav>
        </details>`;
}

function neighbours({ pages }: Site, current: Page): string {
  const at = pages.indexOf(current);
  const link = (page: Page | undefined, rel: string, label: string) =>
    page
      ? `<a rel="${rel}" href="${pageAddress(page.path)}"><span>${label}</span> ${escape(page.content.title)}</a>`
      : "";
  return `<nav class="docs-turn" aria-label="Previous and next page">
            ${link(pages[at - 1], "prev", "Previous")}
            ${link(pages[at + 1], "next", "Next")}
          </nav>`;
}

function origin({ source, generated }: Page): string {
  if (generated) return "";
  return `<p class="docs-origin"><a href="${REPOSITORY}/blob/main/${source}">This page on GitHub</a></p>`;
}

export function pageHtml(site: Site, page: Page): string {
  return `<!doctype html>
<html lang="en">
  ${head(page)}
  <body>
    <div class="site docs">
      ${bar}
      <div class="docs-frame">
        ${menu(site, page)}
        ${contents(page.content.headings)}
        <script src="/fold.js"></script>
        <main id="page" tabindex="-1">
          <article>
${page.content.html}
          </article>
          ${origin(page)}
          ${neighbours(site, page)}
        </main>
      </div>
      <footer class="foot">
        <p>Ohmic is free software under the <a href="${REPOSITORY}/blob/main/LICENSE-MIT">MIT</a> or <a href="${REPOSITORY}/blob/main/LICENSE-APACHE">Apache 2.0</a> licence, at your option. <a href="${BASE}licences.txt">Licences of everything on this page</a>.</p>
        <p>Circuits run in your browser. The page sends nothing and loads nothing from other servers.</p>
      </footer>
    </div>
  </body>
</html>
`;
}
