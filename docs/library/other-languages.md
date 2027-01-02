# Other languages

For Python there is a [package](python.md), which is faster and gives you NumPy arrays, and for C and C++ a [library](c.md), on which a [package for Go](go.md) stands. Any language can
use Ohmic in two more ways: start the program `ohmic` and read what it prints, or send netlists to its HTTP server. The examples here are in Python, as
many people can read it, and need no packages.

| | Start the program | HTTP server |
| --- | --- | --- |
| Good for | Scripts, a few simulations or one large sweep | Many small jobs, other computers, web applications |
| Results | JSON for single values, CSV or raw files for waveforms | JSON, CSV or raw data for both |
| Progress | On standard error, for people | Events while the job runs |
| Several cores | For the points of a sweep | For several jobs |
| `.control` scripts | Yes | No |

Install the program with `cargo install --locked ohmic`. It has to be on the `PATH` for these examples.

## Single values as JSON

`ohmic run - --json` reads a netlist from standard input and prints one JSON object. Name what you want to know with `.meas`:

```python
import json
import subprocess

NETLIST = """How fast does this filter react?
.param r=1k
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
.tran 10u 5m 0 10u
.meas tran half when v(out)=0.5
.end
"""


def simulate(netlist, *options):
    """Runs a netlist and returns the points of its sweep."""
    command = ["ohmic", "run", "-", "--json", *options]
    ran = subprocess.run(
        command, input=netlist, capture_output=True, text=True
    )
    if ran.returncode != 0:
        # Errors in the netlist, with line and column, are on standard error.
        raise RuntimeError(ran.stderr)
    return json.loads(ran.stdout)["points"]


for resistance in ["1k", "2k"]:
    [point] = simulate(NETLIST, "--param", f"r={resistance}")
    for measurement in point["analyses"][0]["measurements"]:
        microseconds = measurement["value"] * 1e6
        print(resistance, measurement["name"], f"{microseconds:.0f} us")
```

It prints:

```text
1k half 693 us
2k half 1386 us
```

- The values of an operating point are in `analyses[0]["values"]`, as in `{"v(out)": 3.0}`.
- `warnings` and `diagnostics` in the object say what to know about the results and the netlist. A measurement without a value has
  `null`, and an `error` that says why.
- The exit code is 0 for success, 1 if an analysis failed or a test bench found an error, and 2 for mistakes in the netlist or the options. It is 3
  if a device uses more of a [rating](../guide/losses.md#ratings) than `.ratings` allows. With 1 and 3 there is still an object, with
  the results that worked. This function gives up instead.
- Add `--no-script` for netlists whose `.control` scripts you do not want to run. Scripts and Verilog modules can write files in the folder of the netlist; with this option nothing in a netlist can.

The guide describes [every member of the object](../guide/command-line.md#output).

## Waveforms as CSV

The JSON object names the tables but does not hold them. `--format csv` prints every number:

```python
import csv
import subprocess

NETLIST = """A sine and what is left of it
V1 in  0   sin(0 1 1k)
R1 in  out 1k
C1 out 0   1u
.tran 5u 10m 5m 5u
.print tran v(in) v(out)
.end
"""

command = ["ohmic", "run", "-", "--format", "csv", "--analysis", "tran"]
ran = subprocess.run(command, input=NETLIST, capture_output=True, text=True, check=True)
rows = [
    {name: float(value) for name, value in row.items()}
    for row in csv.DictReader(ran.stdout.splitlines())
]

print(list(rows[0]))
for name in ["v(in)", "v(out)"]:
    print(name, f"{max(row[name] for row in rows):.3f} V")
```

It prints:

```text
['time', 'v(in)', 'v(out)']
v(in) 1.000 V
v(out) 0.158 V
```

- Choose one analysis with `--analysis`. Otherwise a blank line separates the tables of several.
- The time steps are not even. Interpolate before you use a function that expects even steps, such as an FFT.
- Results of `.ac` have two columns for each signal, `re(v(out))` and `im(v(out))`.
- For long waveforms, let `--output result.raw` write a binary file in the format of ngspice. There are Python packages that read it; we have not
  tested them. The package [ohmic](python.md) needs no files.

## A sweep in one call

Starting a program takes time, so let one call run all variants. It also uses all cores:

```python
import json
import subprocess

NETLIST = """Power in a load
.param load=50
V1 in  0   10
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
.end
"""

command = ["ohmic", "sweep", "-", "--param", "load=10:100:10", "--json"]
ran = subprocess.run(command, input=NETLIST, capture_output=True, text=True, check=True)

powers = {}
for point in json.loads(ran.stdout)["points"]:
    measured = {m["name"]: m["value"] for m in point["analyses"][0]["measurements"]}
    powers[point["parameters"]["load"]] = measured["power"]

best = max(powers, key=powers.get)
print(len(powers), "points, most power at", best, "ohms:", f"{powers[best]:.3f} W")
```

It prints:

```text
10 points, most power at 50 ohms: 0.500 W
```

`--monte-carlo 500 --vary r=gauss:1%` makes random variants, and `--corner` names combinations. See [sweeps on the command
line](../guide/command-line.md#sweeps).

## The HTTP server

`ohmic serve` answers on `http://127.0.0.1:8088`, only to programs on the same computer. A program sends a netlist, asks for the state of its job until it is
done, and fetches the results:

```python
import json
import time
import urllib.error
import urllib.request

SERVER = "http://127.0.0.1:8088"

NETLIST = """A resonant circuit
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  a   {r}
L1 a   out 1m
C1 out 0   1u
.param r=10
.tran 1u 2m 0 1u
.meas tran peak max v(out)
.end
"""


def call(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(SERVER + path, data, {"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as error:
        raise RuntimeError(json.load(error)["error"]["message"]) from None


# Finds mistakes without running anything.
wrong = call("/v1/check", {"netlist": NETLIST.replace("1u\n.param", "1x5\n.param")})
for message in wrong["diagnostics"]:
    print("line", message["line"], message["message"])

job = "/v1/jobs/" + call("/v1/jobs", {"netlist": NETLIST, "parameters": {"r": 20}})["id"]
while (status := call(job))["state"] in ("queued", "running"):
    time.sleep(0.05)
if status["state"] != "done":
    raise RuntimeError(status["error"])

# Few enough points for a plot. Peaks stay visible.
table = call(job + "/tables/0?signals=v(out)&points=100")
time_axis, output = table["columns"]
print(time_axis["unit"], output["name"], f"{max(output['values']):.3f} {output['unit']}")
```

It prints:

```text
line 5 `1x5` is neither a number nor a parameter
s v(out) 1.351 V
```

The guide has [all requests, limits and rules for safety](../guide/server.md), and shows how to follow a job while it runs.

### A client from the description

The server describes itself in the format OpenAPI 3.1, at `/v1/openapi.json`. Tools for many languages make a client from such a description. We have
not tested any of these tools. The description lists each request with its fields:

```python
import json
import urllib.request

with urllib.request.urlopen("http://127.0.0.1:8088/v1/openapi.json") as answer:
    description = json.load(answer)

print("OpenAPI", description["openapi"])
for path, methods in description["paths"].items():
    for method, operation in methods.items():
        print(method.upper(), path, "-", operation["summary"])
```

It prints:

```text
OpenAPI 3.1.0
GET /v1/health - Whether the server answers
GET /v1/openapi.json - This description
GET /v1/version - Version, load and limits
POST /v1/check - Find errors in a netlist without running it
GET /v1/jobs - Every job, the newest first
POST /v1/jobs - Simulate a netlist
GET /v1/jobs/{id} - State and progress of a job
DELETE /v1/jobs/{id} - Stop a job and forget its results
POST /v1/jobs/{id}/cancel - Stop a job and keep its results so far
GET /v1/jobs/{id}/events - Progress and rows while the job runs
GET /v1/jobs/{id}/measurements - Results of `.meas` and `.four`
GET /v1/jobs/{id}/tables - The tables of a job, without their numbers
GET /v1/jobs/{id}/tables/{table} - The numbers of one table
```

## Languages that call functions of C

Julia, C#, Lua, Zig and many others can call a shared library. The one for [C and C++](c.md) suits them: its functions take and give only numbers, texts, arrays, structs and handles, and errors are
return values. A pointer to options may be null. We have tried this only from C and C++, and from Go, which has a [package](go.md) of its own.
