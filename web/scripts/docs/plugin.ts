/** Gives the pages of the documentation to Vite, which has no files for them. */

import { join } from "node:path";
import { type Connect, type Plugin, runnerImport, type ViteDevServer } from "vite";
import { BASE, root, web } from "./address.ts";
import { pageHtml } from "./layout.ts";
import type { Site } from "./site.ts";

/** What the search knows; loaded once somebody searches. */
const INDEX = "virtual:docs-index";

/** Reads all pages. The code for it uses that of the page, which only Vite can load. */
async function buildSite(): Promise<Site> {
  const { module } = await runnerImport<typeof import("./site.ts")>(join(web, "scripts/docs/site.ts"), {
    configFile: false,
    logLevel: "error",
  });
  return module.buildSite();
}

const fileOf = (path: string) => join(web, "docs", path, "index.html");

function searchIndex({ pages }: Site): string {
  const index = pages.map(({ path, content: { title, sections } }) => ({ path, title, sections }));
  return `export default ${JSON.stringify(index)};`;
}

/** Serves the pages while somebody writes them. Each request reads the Markdown again. */
function serve(server: ViteDevServer): Connect.NextHandleFunction {
  return async (request, response, next) => {
    const [address = ""] = (request.originalUrl ?? "").split(/[?#]/);
    const [, path] = /^docs\/(?:(.+)\/)?$/.exec(address.slice(BASE.length)) ?? [null, null];
    if (path === null) return next();
    try {
      const site = await buildSite();
      const page = site.pages.find((page) => page.path === (path ?? ""));
      if (!page) return next();
      for (const problem of site.problems) server.config.logger.warn(problem);
      response.setHeader("Content-Type", "text/html");
      response.end(await server.transformIndexHtml(address, pageHtml(site, page)));
    } catch (error) {
      next(error);
    }
  };
}

export function docsPlugin(): Plugin {
  let site: Site;
  return {
    name: "ohmic-docs",
    async config(_config, { command }) {
      if (command !== "build") return;
      site = await buildSite();
      if (site.problems.length > 0) throw new Error(`documentation:\n${site.problems.join("\n")}`);
      return { build: { rolldownOptions: { input: site.pages.map(({ path }) => fileOf(path)) } } };
    },
    resolveId(id) {
      if (id === INDEX) return `\0${INDEX}`;
      return site?.pages.some(({ path }) => fileOf(path) === id) ? id : null;
    },
    async load(id) {
      if (id === `\0${INDEX}`) return searchIndex(site ?? (await buildSite()));
      const page = site?.pages.find(({ path }) => fileOf(path) === id);
      return page ? pageHtml(site, page) : null;
    },
    configureServer(server) {
      const docs = join(root, "docs");
      server.watcher.add(docs);
      server.watcher.on("change", (file) => {
        if (file.startsWith(docs)) server.ws.send({ type: "full-reload" });
      });
      server.middlewares.use(serve(server));
    },
  };
}
