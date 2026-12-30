# Your own web page

The [simulator of this site](https://cyberdynecorp.github.io/ohmic/#/simulator) is the crate `ohmic-wasm`, compiled to WebAssembly, a kind of machine code
for browsers. You can put the same module into a page of your own. The circuits are then simulated on the computer of the visitor, and you need no
server besides one for plain files.

There is **no npm package**. The module is made for the page of Ohmic, so you build it yourself, and its functions and events may change with every version.

## Get the module

You need Rust, Node 22.12 or later, and [just](https://github.com/casey/just):

```sh
git clone https://github.com/CyberdyneCorp/ohmic
cd ohmic
just web-setup                                # once: wasm-bindgen and the packages of the page
npm --prefix web run wasm
ls web/src/wasm
```

Copy two of these files next to your page: `ohmic_wasm.js` and `ohmic_wasm_bg.wasm`. The second one has 9.6 MB, or 3.8 MB when your
server compresses it with gzip.

## Functions

| Function | Does |
| --- | --- |
| `start()`, the default export | Loads the module. Wait for it before anything else |
| `check(request)` | Compiles a netlist and returns a report with errors and warnings, without running it |
| `convertSchematic({ files })` | Makes the netlist of a schematic of KiCad. `files` has the texts of the drawing, its sheets, the project and the libraries by name. Returns `{ netlist, sheet, diagnostics }`, where `netlist` is `null` if there are errors and `sheet` is the name of the first sheet |
| `simulate(request, listener)` | Runs a netlist and calls `listener` with one event after the other. Returns when all is done |
| `version()` | The version as text |

A request is an object. Only `netlist` is needed. Look out for typing errors: a member with another name is ignored without a message.

| Member | Holds |
| --- | --- |
| `netlist` | The text. Its first line is the title |
| `files` | Texts for `.include` and `.lib`, by relative path: `{ "diodes.lib": "..." }` |
| `parameters` | Values in place of those of `.param`, as numbers: `{ r: 2000 }` |
| `analyses` | Run only these, such as `["tran"]` |
| `limits` | How large a simulation may be, see [below](#limits) |

## A page with a circuit

`simulate` blocks the thread that calls it until the simulation is over. In the page itself, nothing would move or react meanwhile. So let a **worker**
do it, a script with a thread of its own. Save this as `worker.js`:

```js
import start, { simulate } from "./ohmic_wasm.js";

const ready = start();

onmessage = async ({ data }) => {
  try {
    await ready;
    simulate(data, (event) => postMessage(event));
  } catch (error) {
    postMessage({ type: "crashed", message: String(error) });
  }
};
```

And this as `index.html`. It draws the voltage of a capacitor, for a resistance that the visitor chooses:

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>A capacitor charges</title>
  </head>
  <body>
    <label>Resistance in ohms <input id="resistance" type="number" min="1" value="1000" /></label>
    <p id="result" role="status"></p>
    <svg viewBox="0 0 500 105" width="500" role="img" aria-label="Voltage over 5 ms">
      <polyline id="curve" fill="none" stroke="currentColor" />
    </svg>
    <script type="module">
      const netlist = `A capacitor charges
.param r=1k
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
.tran 10u 5m
.print tran v(out)
.meas tran level find v(out) at=1m
.end
`;
      const result = document.querySelector("#result");
      const curve = document.querySelector("#curve");
      const input = document.querySelector("#resistance");
      let worker;

      function run() {
        // The only way to stop a simulation that is still running.
        worker?.terminate();
        worker = new Worker("worker.js", { type: "module" });
        const tables = [];
        const points = [];

        const show = {
          // Errors in the netlist, and warnings.
          loaded: ({ diagnostics }) => {
            result.textContent = diagnostics.map(({ message }) => message).join(" ");
          },
          table: ({ table, variables }) => {
            tables[table] = variables.map(({ name }) => name);
          },
          // More rows of a table, column by column.
          rows: ({ table, columns }) => {
            const time = columns[tables[table].indexOf("time")].real;
            const output = columns[tables[table].indexOf("v(out)")].real;
            time.forEach((t, row) => points.push(`${t * 1e5},${100 - 95 * output[row]}`));
          },
          "analysis-end": ({ measurements, error }) => {
            const [level] = measurements;
            result.textContent = error ?? `${level.value.toFixed(3)} V after 1 ms`;
          },
          finished: () => curve.setAttribute("points", points.join(" ")),
          crashed: ({ message }) => {
            result.textContent = message;
          },
        };
        worker.onmessage = ({ data }) => show[data.type]?.(data);
        worker.postMessage({ netlist, parameters: { r: Number(input.value) } });
      }

      input.addEventListener("change", run);
      run();
    </script>
  </body>
</html>
```

Serve the folder, for example with `python3 -m http.server`, and open the address that it prints. A browser does not load modules from a file that you open
directly. The page says `0.632 V after 1 ms`, and with 2000 ohms `0.393 V after 1 ms`.

## Events

Each event is an object with a `type`:

| Type | Tells |
| --- | --- |
| `loaded` | The report that `check` gives too. Nothing follows if `runnable` is false |
| `point` | A point of a `.step` sweep begins. Without a sweep there is one |
| `progress` | The finished `fraction` of an analysis, from 0 to 1 |
| `table` | A table begins: its number, name and `variables` |
| `rows` | More rows of a table. Each column has `real` and, for complex results, `imaginary`, both a `Float64Array` |
| `table-end` | A table ends. After an error `complete` is false |
| `analysis-end` | `measurements` of `.meas`, results of `.four`, warnings, `texts` that models in Verilog-A wrote, and the `error`, if any |
| `finished` | The end |

All members are in [`web/src/contracts/events.ts`](../../web/src/contracts/events.ts), which has types for TypeScript. The types that come with
the module itself say `any`.

An error in a netlist is an event. `simulate` throws only if the request is malformed, the listener throws, or the simulator crashes. After a crash, start
a new worker.

## In Node

The module also runs in Node, where it gets the file as bytes. Save this as `run.mjs` beside the two files:

```js
import { readFile } from "node:fs/promises";
import start, { simulate } from "./ohmic_wasm.js";

await start({ module_or_path: await readFile(new URL("ohmic_wasm_bg.wasm", import.meta.url)) });

const netlist = `A divider
V1 in  0   9
R1 in  out 2k
R2 out 0   {load}
.param load=1k
.op
.meas op level find v(out)
.step param load list 1k 2k
.end
`;

simulate({ netlist }, (event) => {
  if (event.type === "point") console.log(event.label);
  if (event.type === "analysis-end") {
    for (const { name, value } of event.measurements) console.log(name, value.toFixed(3));
  }
});
```

It prints:

```text
load=1e3
level 3.000
load=2e3
level 4.500
```

On a computer of your own, the [program](other-languages.md) is the better choice: it uses all cores for a sweep and has none of the following limits.

## Limits

- **One thread.** The points of a sweep run one after the other.
- **No stop button** inside the module. End the worker, as the page above does. What it computed until then has already arrived.
- **No scripts.** `.control` is an error. Files for `.include`, `.lib` and `.hdl` are only those of the request.
- **Models in Verilog-A** need at most 1,000,000 values, all kinds of devices together. Digital modules in Verilog have
  [bounds](../guide/verilog.md#bounds) for their size and for their work at one point of time.
- **Tables** of all elements, such as the points of waveforms, have at most 4,000,000 numbers together. Every copy of a subcircuit counts, and lists of up to
  100 numbers do not.
- **Memory.** The module has at most the 4 GB that WebAssembly can address, and a phone may give it less. So a request has limits, which `limits` can change:

| Member of `limits` | Default | Counts |
| --- | --- | --- |
| `elements` | 20,000 | Elements after subcircuits are expanded |
| `unknowns` | 10,000 | Node voltages and branch currents |
| `sweepPoints` | 500 | Points of `.step` |
| `analysisPoints` | 1,000,000 | Points of one `.dc`, `.ac` or similar analysis |
| `values` | 16,777,216 | Numbers in all results, with 8 bytes each |

- **Security policy.** A page with a Content-Security-Policy needs `'wasm-unsafe-eval'` in `script-src`.
- **File type.** The server should send `.wasm` files as `application/wasm`. Otherwise the module still loads, but later and with a warning.
- **Parts of the page.** The schematic editor and the oscilloscope of this site are not packages either. Their source is in the folder `web`.

We test the page above in Chromium only.
