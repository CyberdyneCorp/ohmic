# Simulation server

`ohmic serve` lets other programs run simulations over HTTP. A program sends a netlist as JSON,
follows the job while it runs, and fetches the results as JSON, CSV, a raw file or a value change dump.

```sh
ohmic serve
```

The server listens on `http://127.0.0.1:8088`, which only this computer can reach. `--port 9000` takes another port, and `--port 0` any free one, which the first message names. Ctrl+C stops it:
running jobs are cancelled, and results are gone, because the server keeps them in memory only.

## A first job

```sh
cat > job.json <<'END'
{
  "name": "RC step",
  "netlist": "RC step\nV1 in 0 pulse(0 1 0 1n 1n 1 2)\nR1 in out {r}\nC1 out 0 1u\n.param r=1k\n.tran 10u 5m\n.meas tran half when v(out)=0.5\n.end\n",
  "parameters": { "r": "2.2k" }
}
END
curl -si http://127.0.0.1:8088/v1/jobs -H 'Content-Type: application/json' -d @job.json
```

The answer comes at once, with status 202. Its `Location` header and its `id` name the job:

```sh
JOB=http://127.0.0.1:8088/v1/jobs/2f0c...
curl -s $JOB                                             # state and progress
curl -s $JOB/measurements                                # .meas and .four
curl -s $JOB/tables                                      # what there is to fetch
curl -s "$JOB/tables/0?signals=v(out)&points=500"        # JSON for a plot
curl -s "$JOB/tables/0?format=csv" -o step.csv
curl -s "$JOB/tables/0?format=raw" -o step.raw           # for `ohmic plot` or ngspice
curl -N "$JOB/events?signals=v(out)"                     # live
curl -s -X DELETE $JOB
```

A job is `queued`, `running`, and then one of these:

| State | Meaning |
| --- | --- |
| `done` | Every analysis finished. `warnings` lists what to know about the results, such as [voltages that nothing decides](accuracy.md#parts-without-a-path-to-ground). One with `"severity": "error"` says that a [test bench](systemverilog.md#assertions-and-messages) found an error |
| `failed` | An analysis failed, or the job reached a limit. `error` and `failures` say why |
| `invalid` | The netlist has errors, which `diagnostics` lists |
| `cancelled` | A client or the end of the server stopped it |

Tables that a failed or cancelled job finished stay available. The last one then has
`"complete": false`.

## Requests

| Request | Answer |
| --- | --- |
| `GET /v1/health` | Whether the server answers. Needs no token |
| `GET /v1/openapi.json` | An OpenAPI description of everything here. Needs no token |
| `GET /v1/version` | Version, waiting and running jobs, limits |
| `POST /v1/check` | Errors and warnings with file, line and column, and `notes`, without running |
| `POST /v1/jobs` | Submits a netlist |
| `GET /v1/jobs` | Every job, the newest first |
| `GET /v1/jobs/{id}` | State, progress, diagnostics, `notes` about the [sources of compiled models](verilog-a.md#compiled-models), warnings about results, `texts` that models wrote, and failures |
| `POST /v1/jobs/{id}/cancel` | Stops the job and keeps its results so far |
| `DELETE /v1/jobs/{id}` | Stops the job and forgets it |
| `GET /v1/jobs/{id}/tables` | The tables with their columns, one for each analysis and sweep point |
| `GET /v1/jobs/{id}/tables/{table}` | The numbers of a table |
| `GET /v1/jobs/{id}/measurements` | Measurements and Fourier analyses |
| `GET /v1/jobs/{id}/events` | Progress and rows while the job runs |

### Submitting and checking

| Field | Meaning |
| --- | --- |
| `netlist` | The text. As always in SPICE, the first line is the title |
| `files` | Texts for `.include` and `.lib`, by relative path |
| `parameters` | Values for top-level `.param` names, as numbers or text such as `"4.7k"` |
| `dialect` | The program that the netlist was written for: `"ngspice"`, `"ngspice-hs"`, `"hspice"`, `"pspice"` or `"ltspice"`. See [dialects](dialects.md) |
| `name` | For your own use. Only for jobs |
| `analyses` | Run only these, such as `["tran"]`. Only for jobs |

### Fetching a table

| Option | Meaning |
| --- | --- |
| `format` | `json`, `csv`, `raw` or `vcd` |
| `signals` | Separated by commas: `v(out)`, `v(a,b)`, `i(v1)`, `vdb(out)`, `vp(out)`, or `all`. Without it you get what `.save` selects, as from `ohmic run` |
| `from`, `to` | A part of the scale, in seconds or hertz. Suffixes are not understood here |
| `points` | Most rows to send. The smallest and largest value of every stretch are kept, so narrow pulses stay visible |

In JSON, `columns` has one entry for each signal. Complex signals also have `imaginary`. A number
that JSON cannot express, such as infinity, becomes `null`. Rows are limited only for plots: leave out
`points` for every number, exactly as simulated.

`vcd` is a [value change dump](command-line.md#value-change-dumps) of a transient analysis, with every digital signal over the whole
time. Then `signals` names the analog ones to add, `bus=d[7:0];sum=c,s1,s0` shows bits as one signal, and `from`, `to` and
`points` are errors. The list of tables names the vectors of Verilog modules and their bits as `buses`.
Files that a module names with `$dumpfile` are never written.

### Following a job

`events` is a stream of [Server-Sent Events](https://html.spec.whatwg.org/multipage/server-sent-events.html).

| Event | Data |
| --- | --- |
| `progress` | Finished sweep points, the analysis, and its finished fraction |
| `table` | The columns of the table that follows |
| `rows` | New rows, column by column. `from` is the number of the first |
| `end` | The final status. The stream ends |

`signals` selects as above, and `rows=false` leaves only progress and the end. A client that sends
the last `id` it got as `Last-Event-ID` continues there, which `EventSource` in browsers does by
itself.

### Errors

Requests that fail have a status from 400 on and this body:

```json
{ "error": { "code": "busy", "message": "too many jobs are waiting; try again later" } }
```

With status 503, wait for the seconds in `Retry-After` and try again.

## A small client

Python needs no extra packages:

```python
import json, time, urllib.request

SERVER = "http://127.0.0.1:8088"

def call(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(SERVER + path, data, {"Content-Type": "application/json"})
    with urllib.request.urlopen(request) as answer:
        return json.load(answer)

netlist = "Divider\nV1 in 0 10\nR1 in out {r}\nR2 out 0 1k\n.param r=1k\n.op\n.end\n"
job = "/v1/jobs/" + call("/v1/jobs", {"netlist": netlist, "parameters": {"r": "3k"}})["id"]
while (status := call(job))["state"] in ("queued", "running"):
    time.sleep(0.1)
if status["state"] != "done":
    raise SystemExit(status["error"])
for column in call(job + "/tables/0?signals=v(out)")["columns"]:
    print(column["name"], column["values"][0], column["unit"])
```

It prints `v(out) 2.5 V`.

## Letting others use the server

Set a token of at least 16 characters, and choose the address:

```sh
OHMIC_TOKEN=$(openssl rand -hex 32) ohmic serve --host 0.0.0.0
ohmic serve --host 0.0.0.0 --token-file /etc/ohmic/token
```

Clients send it as `Authorization: Bearer ...`. The server refuses to listen beyond this computer
without a token, unless you pass `--allow-everyone`.

The server speaks plain HTTP, so a token could be read on the way. Outside a network you trust, keep
the server on 127.0.0.1 and put a reverse proxy with TLS in front. For nginx:

```nginx
location /v1/ {
    proxy_pass http://127.0.0.1:8088;
    proxy_http_version 1.1;
    proxy_read_timeout 1h;       # for events
    client_max_body_size 4m;
}
```

Set a token here too. To the server, every request comes from the proxy on this computer, so without a
token everyone who reaches the proxy can use it.

## Web pages

A web page in your browser can send requests to your own computer. The server therefore refuses
requests that name another origin, and, without a token, those under another name than `localhost` or
a loopback address.

A web page may use the server when you name its origin: `--allow-origin https://lab.example.com`.
`EventSource` cannot send a token; a page that needs one reads the stream with `fetch`.

## What a netlist may do

The server treats every netlist as if a stranger wrote it.

- **Files.** `.include`, `.lib`, `.hdl` and `input_file` of digital sources find only the `files` of the
  request, and those in the folder you name with `--library`. Absolute paths, `..` and symbolic links are
  refused. Everyone who may use the server can read what is in that folder, so keep only models there,
  and let nobody you do not trust write to it.
- **Scripts.** A netlist with `.control` is refused, because scripts can write files and start programs.
- **Models in Verilog-A.** `.hdl` finds the same files, and so does `.osdi`, which reads [the source](verilog-a.md#compiled-models) of a compiled model. A device may need at most 1,000,000 values, and
  all devices with programs of their own together. That is enough for BSIM4, PSP and the
  [other open models](verilog-a.md#checked-models), but not for some forty transistors of BSIM-BULK, BSIM-SOI 101 or
  PSP104 with charges that all choose other options.
- **Digital and mixed Verilog.** Files that end in `.v`, `.sv` or `.vams`, and those that they read with `$readmemh`, are found in the same way. Sizes, and the
  work at one point of time, have [bounds](verilog.md#bounds).

| Limit | Default | Option |
| --- | --- | --- |
| Jobs at the same time | one for each core | `--jobs` |
| Jobs that wait | 64 | `--max-queue` |
| Time for one job | 300 s | `--max-seconds` |
| Time that results are kept | 3600 s | `--keep-seconds` |
| Size of a request | 4096 KiB | `--max-request-kib` |
| Unknowns of a circuit | 50,000 | `--max-unknowns` |
| Points of `.step`, `sweep` and `.alter` | 1000 | `--max-points` |
| Numbers in all tables of the elements: waveforms, `table`, tables of lines. Every copy of a subcircuit counts, and lists of up to 100 numbers do not | 4,000,000 | – |
| Results of one job | 256 MiB | `--max-job-mib` |
| Results of all jobs | 1024 MiB | `--max-total-mib` |

The server also remembers at most 256 jobs, and 64 clients can follow jobs at the same time. When
room runs out, the oldest finished jobs are forgotten first.

**What the limits do not cover:**

- A job notices that it should stop between steps of its work. One factorisation of a large matrix, or
  `.pz` and `.sens` on a large circuit, finishes first. `.pss` checks within its own factorisations.
- The limits for results count the numbers. The memory in use can be about twice that, and the
  circuits themselves come on top. Run the server in a container or service with a memory limit when strangers use it.
- The sweep points of one job run one after another. Submit several jobs to use several cores.
- The server does not limit how many connections one client opens. A reverse proxy can.
