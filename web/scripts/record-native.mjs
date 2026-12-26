// Records what the native program prints, for the parts of the page that do not run in a browser:
//   npm run record [path of ohmic]
// Needs curl, jq, and the program `script` of util-linux, which gives the terminal interface a terminal.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { drawing, screen } from "./terminal.mjs";

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const root = dirname(web);
const ohmic = resolve(process.argv[2] ?? join(root, "target/release/ohmic"));
const save = (name, text) => writeFileSync(join(web, "src/site/records", name), text);
const run = (...args) => execFileSync(ohmic, args, { cwd: root, encoding: "utf8", maxBuffer: 2 ** 28 });
const wait = (milliseconds) => new Promise((done) => setTimeout(done, milliseconds));

save("script.txt", run("run", "examples/script_load_sweep.cir"));

const chance = JSON.parse(
  run(
    ...["sweep", "examples/monte_carlo_filter.cir", "--json", "--monte-carlo", "500", "--seed", "1"],
    ...["--vary", "r=gauss:1%", "--vary", "c=gauss:2%"],
  ),
);
const gains = chance.points.map((point) => findMeasurement(point, "gain"));
save("monte-carlo.txt", `${gains.map((gain) => gain.toPrecision(9)).join("\n")}\n`);

function findMeasurement(point, name) {
  const all = point.analyses.flatMap(({ measurements }) => measurements);
  return all.find((measurement) => measurement.name === name).value;
}

await recordServer();
await recordTerminal();

async function recordServer() {
  const port = 18088 + Math.floor(Math.random() * 1000);
  const address = `http://127.0.0.1:${port}`;
  const server = spawn(ohmic, ["serve", "--port", String(port)], { stdio: "ignore" });
  const folder = mkdtempSync(join(tmpdir(), "ohmic-"));
  try {
    const netlist = "RC step\nV1 in 0 pulse(0 1 0 1n 1n 1 2)\nR1 in out {r}\nC1 out 0 1u\n.param r=1k\n.tran 10u 5m\n.meas tran half when v(out)=0.5\n.end\n";
    writeFileSync(join(folder, "job.json"), JSON.stringify({ netlist, parameters: { r: "2.2k" } }));
    for (let tries = 0; tries < 50; tries += 1) {
      await wait(100);
      const answers = await fetch(`${address}/v1/health`).then(({ ok }) => ok, () => false);
      if (answers) break;
    }
    // The commands run as the page shows them, so that what follows them is their real output.
    const shell = (command, more = {}) =>
      execFileSync("bash", ["-c", command], { cwd: folder, encoding: "utf8", env: { ...process.env, OHMIC: address, ...more } }).trim();
    const submit = "curl -s $OHMIC/v1/jobs \\\n    -H 'Content-Type: application/json' -d @job.json | jq -r .id";
    const id = shell(submit);
    await wait(500);
    const commands = [
      "curl -s $OHMIC/v1/jobs/$ID | jq '{title, state, run_seconds, tables}'",
      "curl -s $OHMIC/v1/jobs/$ID/measurements | jq -c '.points[].measurements[]'",
      "curl -s \"$OHMIC/v1/jobs/$ID/tables/0?signals=v(out)&points=8&format=csv\"",
    ];
    const parts = [
      `$ cat job.json | jq -r .netlist\n${shell("cat job.json | jq -r .netlist")}`,
      `$ ${submit}\n${id}`,
      ...commands.map((command) => `$ ${command}\n${shell(command, { ID: id })}`),
    ];
    save("server.txt", `${parts.join("\n\n")}\n`);
  } finally {
    server.kill();
    rmSync(folder, { recursive: true });
  }
}

async function recordTerminal() {
  const [columns, rows] = [132, 38];
  const command = `stty cols ${columns} rows ${rows}; exec '${ohmic}' tui examples/rectifier.cir`;
  const env = { ...process.env, TERM: "xterm-256color", COLORTERM: "truecolor" };
  delete env.NO_COLOR;
  const terminal = spawn("script", ["-qfec", command, "/dev/null"], { cwd: root, env });
  const chunks = [];
  terminal.stdout.on("data", (chunk) => chunks.push(chunk));
  await wait(4000);
  const output = Buffer.concat(chunks).toString("utf8");
  terminal.stdin.write("\x11");
  await wait(300);
  terminal.kill();
  const cells = screen(output, columns, rows, { ink: "#d0d0d0", ground: "#101010" });
  const text = "The terminal interface: the netlist of a rectifier on the left, its waveforms and signals on the right";
  save("tui.svg", drawing(cells, text));
}
