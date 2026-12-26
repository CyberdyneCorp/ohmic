/**
 * Puts the documentation that `cargo doc` makes of all crates into `dist/api`, and checks
 * that every link to it leads somewhere. Run it after `vite build`, which empties `dist`.
 */

import { execFileSync } from "node:child_process";
import { cpSync, existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BASE, pageAddress, root, web } from "./docs/address.ts";

const dist = join(web, "dist");
const made = join(process.env["CARGO_TARGET_DIR"] ?? join(root, "target"), "doc");
const api = join(dist, "api");

/** All files of a folder and its folders. */
const files = (folder: string): string[] =>
  readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));

function build(): void {
  // Pages of crates that no longer exist would stay.
  rmSync(made, { recursive: true, force: true });
  const args = ["doc", "--locked", "--workspace", "--exclude", "ohmic-cli", "--no-deps", "--all-features"];
  const env = { ...process.env, RUSTDOCFLAGS: "-D warnings" };
  execFileSync("cargo", args, { cwd: root, stdio: "inherit", env });
}

/** `cargo doc` makes no first page for many crates. The documentation has one. */
function firstPage(): string {
  const address = pageAddress("library/api");
  return `<!doctype html>
<html lang="en">
  <meta charset="utf-8" />
  <title>API of Ohmic</title>
  <meta http-equiv="refresh" content="0; url=${address}" />
  <a href="${address}">API of the crates</a>
</html>
`;
}

/** Links of the documentation into the API that lead nowhere. */
function deadLinks(): string[] {
  const pages = files(join(dist, "docs")).filter((file) => file.endsWith(".html"));
  return pages.flatMap((page) => {
    const links = [...readFileSync(page, "utf8").matchAll(/href="([^"]+)"/g)].map(([, href = ""]) => href);
    return links
      .filter((href) => href.startsWith(`${BASE}api/`))
      .filter((href) => !leadsSomewhere(href.slice(BASE.length)))
      .map((href) => `${page.slice(dist.length)}: ${href}`);
  });
}

function leadsSomewhere(address: string): boolean {
  const [path = "", anchor] = address.split("#", 2);
  const file = join(dist, path.endsWith("/") ? `${path}index.html` : path);
  return existsSync(file) && (!anchor || readFileSync(file, "utf8").includes(`id="${anchor}"`));
}

if (!existsSync(join(dist, "docs"))) throw new Error("run `npm run build` first");
const start = performance.now();
build();
rmSync(api, { recursive: true, force: true });
cpSync(made, api, { recursive: true, filter: (path) => !path.endsWith(".lock") });
writeFileSync(join(api, "index.html"), firstPage());
const dead = deadLinks();
if (dead.length > 0) throw new Error(`links to the API that lead nowhere:\n${dead.join("\n")}`);
const all = files(api);
const megabytes = all.reduce((sum, file) => sum + statSync(file).size, 0) / 1e6;
const seconds = (performance.now() - start) / 1000;
console.log(`dist/api: ${all.length} files, ${megabytes.toFixed(1)} MB, in ${seconds.toFixed(0)} s`);
