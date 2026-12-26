// Compiles the simulator to web/src/wasm/: cargo, wasm-bindgen, wasm-opt.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const root = dirname(web);
const out = join(web, "src/wasm");
// What every browser has that this page supports. wasm-opt may use no more.
const features = [
  "bulk-memory",
  "extended-const",
  "multivalue",
  "mutable-globals",
  "nontrapping-float-to-int",
  "reference-types",
  "sign-ext",
];

function run(program, args, options = {}) {
  return execFileSync(program, args, { cwd: root, stdio: "inherit", ...options });
}

/** Finds the wasm-bindgen program, whose version must match the library. */
function findBindgen() {
  const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
  const wanted = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(lock)?.[1];
  const program = process.env.WASM_BINDGEN ?? "wasm-bindgen";
  let found = "nothing";
  try {
    found = run(program, ["--version"], { stdio: "pipe" }).toString().trim().split(" ")[1];
  } catch {
    // The message below says what to do.
  }
  if (found !== wanted) {
    console.error(
      `\`${program}\` must have version ${wanted}, found ${found}. Install it with\n` +
        `  cargo install wasm-bindgen-cli --version ${wanted} --locked\n` +
        "or name it in the environment variable WASM_BINDGEN.",
    );
    process.exit(1);
  }
  return program;
}

const bindgen = findBindgen();
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
run("cargo", [
  ...["build", "--locked", "--package", "ohmic-wasm", "--lib"],
  ...["--profile", "web", "--target", "wasm32-unknown-unknown"],
]);
const compiled = join(target, "wasm32-unknown-unknown/web/ohmic_wasm.wasm");
if (existsSync(out)) rmSync(out, { recursive: true });
run(bindgen, ["--target", "web", "--out-dir", out, compiled]);

const wasm = join(out, "ohmic_wasm_bg.wasm");
const optimize = join(web, "node_modules/binaryen/bin/wasm-opt");
const flags = features.map((feature) => `--enable-${feature}`);
run(process.execPath, [optimize, "-O3", ...flags, wasm, "-o", wasm]);
const packed = gzipSync(readFileSync(wasm), { level: 9 }).length;
const kilobytes = (bytes) => `${(bytes / 1000).toFixed(0)} kB`;
console.log(`ohmic_wasm_bg.wasm: ${kilobytes(statSync(wasm).size)}, ${kilobytes(packed)} with gzip`);
