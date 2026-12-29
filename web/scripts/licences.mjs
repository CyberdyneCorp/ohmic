// Writes public/licences.txt: the licences of everything that the page serves.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const root = dirname(web);

/** The texts of all licence files in a folder. */
function licenceTexts(folder) {
  const files = existsSync(folder) ? readdirSync(folder) : [];
  const chosen = files.filter((file) => /^(licen[cs]e|copying|notice|copyright)/i.test(file)).sort();
  return chosen.map((file) => readFileSync(join(folder, file), "utf8").trim());
}

/** Packages that end up in the page, not those that only build it. */
function npmPackages() {
  const lock = JSON.parse(readFileSync(join(web, "package-lock.json"), "utf8"));
  return Object.entries(lock.packages)
    .filter(([path, { dev }]) => path !== "" && !dev)
    .map(([path, { version, license }]) => {
      const name = path.replace(/^.*node_modules\//, "");
      return { name, version, license, texts: licenceTexts(join(web, path)) };
    });
}

/** Crates inside the WebAssembly file. */
function crates() {
  const args = [
    ...["metadata", "--locked", "--format-version", "1"],
    ...["--filter-platform", "wasm32-unknown-unknown"],
  ];
  const options = { cwd: root, maxBuffer: 2 ** 28 };
  const { packages, resolve } = JSON.parse(execFileSync("cargo", args, options));
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
  const start = packages.find(({ name }) => name === "ohmic-wasm").id;
  const found = new Set([start]);
  for (const id of found) {
    const normal = nodes.get(id).deps.filter((dep) => dep.dep_kinds.some(({ kind }) => kind === null));
    for (const { pkg } of normal) found.add(pkg);
  }
  return packages
    .filter(({ id, source }) => found.has(id) && source !== null)
    .map(({ name, version, license, manifest_path: path }) => {
      return { name, version, license, texts: licenceTexts(dirname(path)) };
    });
}

const own = ["LICENSE-MIT", "LICENSE-APACHE"].map((file) => readFileSync(join(root, file), "utf8"));
const ohmic = { name: "Ohmic", version: "", license: "MIT OR Apache-2.0", texts: own };
// Its terms ask that the notice and these texts go with every copy.
const bsimFolder = join(root, "crates/ohmic-bsim");
const bsimTerms = readdirSync(join(bsimFolder, "LICENSES")).sort();
const bsim = {
  name: "BSIM models in Ohmic",
  version: "",
  license: "Terms of the University of California, Berkeley, BSD-3-Clause and ECL-2.0",
  texts: ["NOTICE.md", ...bsimTerms.map((file) => join("LICENSES", file))].map((file) =>
    readFileSync(join(bsimFolder, file), "utf8").trim(),
  ),
};
const hicum = {
  name: "HICUM Level 2 in Ohmic",
  version: "",
  license: "Terms of Michael Schroter",
  texts: [readFileSync(join(root, "crates/ohmic-hicum/NOTICE.md"), "utf8").trim()],
};
const hisimFolder = join(root, "crates/ohmic-hisim");
const hisimTerms = readdirSync(join(hisimFolder, "LICENSES")).sort();
const hisim = {
  name: "HiSIM2 and HiSIM_HV in Ohmic",
  version: "",
  license: "Terms of Hiroshima University and STARC",
  texts: ["NOTICE.md", ...hisimTerms.map((file) => join("LICENSES", file))].map((file) =>
    readFileSync(join(hisimFolder, file), "utf8").trim(),
  ),
};
// `cargo doc` brings its own fonts and scripts, and `npm run api` publishes them.
const rustdoc = {
  name: "Fonts and scripts of the API documentation",
  version: "",
  license: "MIT OR Apache-2.0, and SIL Open Font License 1.1",
  texts: ["The folder api/static.files has them, with the file COPYRIGHT and the licence of every font."],
};
const all = [ohmic, bsim, hicum, hisim, rustdoc, ...npmPackages(), ...crates()];
const missing = all.filter(({ license, texts }) => !license || texts.length === 0);
if (missing.length > 0) {
  console.error(`no licence text: ${missing.map(({ name }) => name).join(", ")}`);
  process.exit(1);
}
const line = "=".repeat(78);
const sections = all.map(({ name, version, license, texts }) =>
  [line, `${name} ${version}`.trim(), license, line, "", ...texts, ""].join("\n"),
);
writeFileSync(join(web, "public/licences.txt"), sections.join("\n"));
console.log(`licences.txt: ${all.length} packages`);
