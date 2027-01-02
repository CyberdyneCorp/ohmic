# Go

The package `github.com/CyberdyneCorp/ohmic/go` simulates netlists inside your Go program. Signals are slices of `float64` and `complex128`, a `context.Context` stops a run, and rows can
come while they are computed. It does what the [Python package](python.md) does, but for the points under [what is missing](#what-is-missing), and it also compares layouts with their schematics.

```go
// The voltage of a divider, and how a capacitor behind it charges.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `A divider with a capacitor
.param r=2k
V1 in  0   9
R1 in  out {r}
R2 out 0   1k
C1 out 0   1u ic=0
.op
.tran 10u 5m uic
.meas tran half when v(out)=1.5
`

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		return err
	}
	defer circuit.Close()

	// An empty text runs all analyses of the netlist.
	results, err := circuit.Run(ctx, "", nil)
	defer results.Close()
	if err != nil {
		return err
	}

	op, err := results.Analysis("op")
	if err != nil {
		return err
	}
	level, err := op.Value("v(out)")
	if err != nil {
		return err
	}
	fmt.Printf("%s: %.2f V\n", circuit.Title(), level)

	tran, err := results.Analysis("tran")
	if err != nil {
		return err
	}
	// Both are ordinary slices of float64.
	time, err := tran.Scale()
	if err != nil {
		return err
	}
	output, err := tran.Real("v(out)")
	if err != nil {
		return err
	}
	half, err := tran.Measurement("half")
	if err != nil {
		return err
	}
	last := len(time) - 1
	fmt.Printf("half after %.0f us, %.2f V after %.0f ms\n", half*1e6, output[last], time[last]*1e3)
	return nil
}
```

It prints:

```text
A divider with a capacitor: 3.00 V
half after 462 us, 3.00 V after 5 ms
```

- The first line of a netlist is its title. The [tutorial](../tutorial/README.md) teaches the rest.
- `defer results.Close()` stands before the look at the error, because a run that fails can still give results. Closing `nil` does nothing.
- The solver chooses the time steps, so each row has its own time.

Every program on this page is complete. The tests of the package run each one.

## Install it

There are no compiled libraries to download yet, so you build the simulator once. You need

- Go 1.24 or later,
- [Rust](https://rustup.rs) 1.88 or later,
- a C compiler and `pkg-config`, as `apt install build-essential pkg-config` or `brew install pkgconf` installs them.

Build the library:

```sh
git clone https://github.com/CyberdyneCorp/ohmic
cd ohmic
cargo build --locked --release -p ohmic-capi
export PKG_CONFIG_PATH=$PWD/crates/ohmic-capi/pkgconfig
```

Then, in the folder of your program:

```sh
go mod init example.com/mine
go mod edit -replace github.com/CyberdyneCorp/ohmic/go=/path/to/ohmic/go
go get github.com/CyberdyneCorp/ohmic/go
go build
```

The `replace` takes the package from the same copy of the repository as the library, so that both fit together. Without it, `go get github.com/CyberdyneCorp/ohmic/go@main` downloads the package, and the library
has to be from the same commit or a later one. With a library that is too old the linker misses functions. With one that no longer fits, the first call gives an error that says so.

`PKG_CONFIG_PATH` has to be set whenever Go compiles the package. `go env -w` does not know this variable, so write it into the profile of your shell.

**After you build the library again, remove your old program or run `go clean -cache`.** Go does not look into libraries and would take the old one.

It has been tried on Linux with Go 1.24 and 1.27. On macOS the automatic tests are meant to run it, which has not happened yet. It has not been tried on Windows.

### Static or shared

By default the **static** library becomes a part of your program. The program is one file, as is usual in Go, and runs on a computer without Ohmic. The first program above has 25 MB then. Build tags choose otherwise:

| Tag | Library | You say where it is with |
| --- | --- | --- |
| none | Static | `PKG_CONFIG_PATH`, for the package `ohmic-static` |
| `ohmic_shared` | Shared | `PKG_CONFIG_PATH`, for the package `ohmic`. The program also has to find the library when it starts |
| `ohmic_flags` | Yours | `CGO_CFLAGS` and `CGO_LDFLAGS`, without `pkg-config` |

```sh
CGO_LDFLAGS="-Wl,-rpath,/path/to/ohmic/target/release" go build -tags ohmic_shared
CGO_CFLAGS="-I/path/to/ohmic/crates/ohmic-capi/include" \
    CGO_LDFLAGS="/path/to/ohmic/target/release/libohmic_capi.a -ldl -lpthread" go build -tags ohmic_flags
```

The shared library is for several programs on one computer, which are then small (3 MB), and for programs that contain another static library written in Rust, as two of them can have the same names inside.

A program with the static library contains models from others, whose [notices](https://github.com/CyberdyneCorp/ohmic/blob/main/crates/ohmic-capi/THIRD-PARTY.md) have to stay with every copy.

## Run analyses

| Call | Does |
| --- | --- |
| `ohmic.Parse(ctx, text, options)` | Reads a netlist from a text |
| `ohmic.Open(ctx, path, options)` | Reads a file with those that it includes, or a schematic of KiCad |
| `circuit.Run(ctx, "", nil)` | Runs all analyses of the netlist |
| `circuit.Run(ctx, "tran", nil)` | Runs the `.tran` of the netlist |
| `circuit.Run(ctx, ".ac dec 10 1 1meg", nil)` | Runs this one in place of those of the netlist. Every [analysis](../guide/analyses.md) works |
| `circuit.WithValues(map[string]float64{"r": 5e3})` | Gives a circuit with other values: of a `.param`, or of a device, as in `"r2[r]"` |
| `circuit.WithAnalyses(".tran 1u 1m")` | Gives a circuit with other analyses. Do this once if you run the same ones for many values |
| `circuit.Sweep(ctx, axes, "", nil)` | Runs every combination of values |

`options` are structs, and `nil` is good for most. `LoadOptions` has the dialect and values of parameters, and `RunOptions` the signals to keep, the number of threads and a function for the progress. Models in
[Verilog-A](../guide/verilog-a.md) are loaded by the `.hdl` statement of the netlist. Names of files can have variables of the environment, such as `$PDK_ROOT`. `ohmic.ParseNumber("4.7k")` reads a number as SPICE writes it.

Results have points, a point has analyses, and an analysis has one or more tables:

| Call | Gives |
| --- | --- |
| `results.Analysis("tran")` | The analysis at the only or first point |
| `results.Len()`, `results.Point(i)` | The points of a sweep, each with its `Values` |
| `analysis.Real("v(out)")`, `analysis.Complex("v(out)")` | A signal. After `.ac` they are complex, and `Real("vdb(out)")` has the decibels |
| `analysis.Scale()` | The time, the frequency or the swept value |
| `analysis.Value("v(out)")` | The one number after `.op`, also of a value inside a device, such as `"@m1[gm]"` |
| `analysis.Measurement("name")` | The result of a `.meas`, or an error with the reason why there is none |
| `analysis.Measurements()` | All of them. Those without a value are `NaN` |
| `analysis.Fourier()`, `analysis.Output()` | The results of `.four`, and what models write |
| `analysis.Tables()`, `analysis.Table("integrated noise")` | The parts of an analysis that has several |
| `results.Warnings()`, `circuit.Warnings()` | What you should know although it worked, with codes and places |

## A sweep on all cores

```go
// The power in a load, for many loads at once.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
`

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		return err
	}
	defer circuit.Close()

	var loads []float64
	for load := 10.0; load <= 100; load += 10 {
		loads = append(loads, load)
	}
	// This uses all cores. RunOptions.Jobs sets another number of threads.
	results, err := circuit.Sweep(ctx, []ohmic.Axis{
		{Name: "load", Values: loads},
		{Name: "supply", Values: []float64{5, 10}},
	}, "", nil)
	defer results.Close()
	if err != nil {
		return err
	}

	most, best := 0.0, map[string]float64{}
	for index := range results.Len() {
		point, err := results.Point(index)
		if err != nil {
			return err
		}
		op, err := point.Analysis("op")
		if err != nil {
			return err
		}
		power, err := op.Measurement("power")
		if err != nil {
			return err
		}
		if power > most {
			most, best = power, point.Values
		}
	}
	fmt.Printf("%d points, most power %.3f W with %v\n", results.Len(), most, best)
	return nil
}
```

It prints:

```text
20 points, most power 0.500 W with map[load:50 supply:10]
```

The library spreads the points over threads of its own. So one call of `Sweep` needs no goroutines, and is faster than many calls of `Run`. `SweepPoints` takes a list of points instead, such as random ones.

## Rows while they are computed

`circuit.Rows` prepares a run, and `Blocks` is an iterator over its rows:

```go
// Follows an oscillation while it is computed, and ends the run once it has died away.
package main

import (
	"context"
	"fmt"
	"log"
	"math"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

// It would run for 10 s, with a row at least every 10 us.
const netlist = `A tank circuit
L1 a 0 1m ic=0
C1 a 0 1u ic=1
R1 a 0 1k
.tran 10u 10 uic
`

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		return err
	}
	defer circuit.Close()

	rows := circuit.Rows(ctx, "", &ohmic.RowsOptions{BlockRows: 100})
	large := 0.0
	for block := range rows.Blocks() {
		voltage := block.Index("v(a)")
		now := 0.0
		for row := range block.Count {
			now = block.At(row, 0)
			if math.Abs(block.At(row, voltage)) > 0.01 {
				large = now
			}
		}
		if now > large+2e-3 {
			// This ends the run.
			break
		}
	}
	results, err := rows.Results()
	defer results.Close()
	if err != nil {
		return err
	}
	fmt.Printf("below 10 mV after about %.0f ms\n", large*1e3)

	// The rows until then are there, as after any other run.
	tran, err := results.Analysis("tran")
	if err != nil {
		return err
	}
	table, err := tran.Table("tran")
	if err != nil {
		return err
	}
	fmt.Println("there are rows:", table.Rows > 0, "- all of them:", table.IsComplete)
	return nil
}
```

It prints:

```text
below 10 mV after about 9 ms
there are rows: true - all of them: false
```

- A `break` ends the run without an error. If the context ends, the loop ends too, and `Results` gives the error. In both cases the results have the rows so far.
- A block is a copy that you can keep. `Row(i)`, `At(row, signal)` and `ComplexAt(row, signal)` read it.
- The loop may do everything, also run other analyses or panic. The simulation goes on meanwhile, and waits if several blocks are not taken yet.
- `RowsOptions` has the signals to keep (`.save` and `.print` of the netlist leave none out), a raw file that gets the rows, and `Discard`, which keeps them out of the results. With `Discard` a program needed 20 MB for 0.2 million rows and 21 MB for 10 million.
- This is for one point at a time: a netlist with `.step` is refused.

## A circuit beside a controller

`circuit.Live` begins a transient analysis that waits for your program. Sources written with `external` follow what the program says, as
[running step by step](running.md#step-by-step-beside-another-program) describes for Rust:

```go
// A circuit beside a control loop: the program looks at a capacitor once in a millisecond, and turns its pin on below
// 2.5 V.
package main

import (
	"context"
	"fmt"
	"log"
	"slices"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `A program charges a capacitor
Vpin pin 0   external rser=30
R1   pin out 10k
C1   out 0   1u
R2   out 0   100k
`

// edge is how long the pin takes to change its level.
const edge = 1e-6

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		return err
	}
	defer circuit.Close()
	// An hour surely suffices.
	live, err := circuit.Live(ctx, ".tran 100u 3600")
	if err != nil {
		return err
	}
	defer live.Close()

	level := 0.0
	var seen []float64
	for millisecond := range 200 {
		now := float64(millisecond) * 1e-3
		output, err := live.Value("v(out)")
		if err != nil {
			return err
		}
		if millisecond > 20 {
			seen = append(seen, output)
		}
		if wanted := control(output); wanted != level {
			err := live.Drive("vpin", ohmic.SourcePoint{Time: now, Value: level},
				ohmic.SourcePoint{Time: now + edge, Value: wanted})
			if err != nil {
				return err
			}
			level = wanted
		}
		if err := live.GoOn(ctx, now+1e-3); err != nil {
			return err
		}
	}
	fmt.Printf("between %.2f V and %.2f V\n", slices.Min(seen), slices.Max(seen))
	return nil
}

// control is the program of the controller: the voltage of its pin for what it measures.
func control(measured float64) float64 {
	if measured < 2.5 {
		return 5
	}
	return 0
}
```

It prints:

```text
between 2.24 V and 2.71 V
```

`GoOn` ends exactly at the time that you name. `GoOnWithRows` also gives the rows of this slice, as results to close. `SetResistance` changes the resistance in series with a source, and `math.Inf(1)` disconnects it.

## Limits, tolerances and faults

A [specification](../guide/specifications.md) says what a circuit must do:

```go
// Does a regulator keep its limits, which part matters most, and what if one fails? Run it in the main folder of Ohmic.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	specification, err := ohmic.OpenSpecification(ctx, "examples/what_if/regulator.spec", nil)
	if err != nil {
		return err
	}
	defer specification.Close()

	// What is found needs no Close.
	verification, err := specification.Verify(ctx, nil)
	if err != nil {
		return err
	}
	for _, result := range verification.Limits {
		fmt.Printf("%s: %v, at worst %.3g %s under condition %d\n", result.Limit.Measurement, result.Verdict,
			result.Worst.Value, result.Limit.Unit, result.Worst.Condition)
	}

	ranking, err := specification.Rank(ctx, nil)
	if err != nil {
		return err
	}
	level := ranking.Measurements[0]
	// The largest come first.
	for _, effect := range level.Conditions[0].Effects[:3] {
		fmt.Printf("%s moves the %s by %+.0f mV\n", effect.Part.Name, level.Measurement, effect.Up*1e3)
	}
	if level.TightenFirst != nil {
		fmt.Printf("tighten %s first\n", level.TightenFirst.Name)
	}

	report, err := specification.Faults(ctx, nil)
	if err != nil {
		return err
	}
	harmless := 0
	for _, fault := range report.Faults {
		if fault.Outcome == ohmic.FaultKept {
			harmless++
		}
	}
	fmt.Printf("%d of %d faults do no harm\n", harmless, len(report.Faults))
	return nil
}
```

It prints:

```text
level: pass, at worst 3.31 V under condition 2
dip: pass, at worst 3.3 V under condition 1
peak: pass, at worst 3.32 V under condition 2
current: pass, at worst -0.303 A under condition 1
vref moves the level by +50 mV
r2 moves the level by -8 mV
r1 moves the level by +8 mV
tighten vref first
11 of 36 faults do no harm
```

| Method | The same as |
| --- | --- |
| `Verify` | [`ohmic verify`](../guide/specifications.md) |
| `Optimize` | [`ohmic optimize`](../guide/optimization.md). `Optimum.Values()` of the result has the values that it found |
| `Rank`, `Faults` | [`ohmic rank` and `ohmic faults`](../guide/what-if.md) |

- A limit that is missed is no error: look at `Verdict`.
- Conditions and samples count from 1, as on the command line. 0 means none.
- A missing number is `NaN`, and a missing struct is `nil`. `Reason` beside a number says why.
- `JSON` is the document that the command writes with `--json`.
- After the end of the context there is an error, and beside it the result with what was finished, if anything was.

## A layout and its schematic

`ohmic.Compare` does what [`ohmic lvs`](../guide/lvs.md) does:

```go
// Compares a layout with two schematics. Run it in the main folder of Ohmic.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

func main() {
	for _, schematic := range []string{"examples/lvs/inverter.spice", "examples/lvs/inverter_open.spice"} {
		if err := compare(context.Background(), "examples/lvs/inverter.gds", schematic); err != nil {
			log.Fatal(err)
		}
	}
}

func compare(ctx context.Context, layout, schematic string) error {
	found, err := ohmic.Compare(ctx, ohmic.Input{Path: layout}, ohmic.Input{Path: schematic},
		&ohmic.LayoutOptions{Process: "sky130"})
	if err != nil {
		return err
	}
	fmt.Printf("%s: %v\n", schematic, found.Verdict)
	fmt.Printf("  nets: %d in the layout, %d in the schematic\n", found.Nets[0], found.Nets[1])
	for _, device := range found.LonelyInSchematic {
		fmt.Printf("  only in the schematic: %s, a %s\n", device.Name, device.Model)
	}
	// Also after a match: a warning can hide a mistake.
	for _, warning := range found.Warnings {
		fmt.Printf("  %v\n", warning)
	}
	return nil
}
```

It prints:

```text
examples/lvs/inverter.spice: match
  nets: 4 in the layout, 4 in the schematic
examples/lvs/inverter_open.spice: mismatch
  nets: 4 in the layout, 5 in the schematic
  only in the schematic: x1, a sky130_fd_pr__pfet_01v8_hvt
```

A mismatch is no error. Read `Warnings` also after a match: a warning can hide a mistake, and `ohmic lvs --strict` refuses a comparison that has any. `Input.Data` takes a layout from memory, and `ohmic.Extract` gives the
circuit of a layout alone. `ComparedOnce` names the [cells that were compared once](../guide/lvs.md#cells-that-repeat) for all their calls, and `Flat` compares every device. `Libraries` has the files with the cells of a schematic, which can also be [in Verilog](../guide/lvs.md#schematics-in-verilog), `BlackBoxes` names [cells of which only the pins count](../guide/lvs.md#cells-as-black-boxes), and `NotChecked` names [what the verdict does not cover](../guide/lvs.md#what-was-not-checked). The end of the context takes effect only between the steps: reading, finding the devices, comparing.

## Errors

```go
// A mistake in a netlist, a circuit without an answer, and a run that takes too long.
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"time"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const mistake = `A netlist with a mistake
V1 in  0   5
R1 in  out 1k5
R2 out 0   1k
`

const conflict = `Two sources disagree about one node
V1 a 0 1
V2 a 0 2
R1 a 0 1k
.op
`

const endless = `Ten seconds in steps of a nanosecond
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
`

func main() {
	_, err := ohmic.Parse(context.Background(), mistake, nil)
	var failure *ohmic.Error
	if errors.As(err, &failure) {
		for _, message := range failure.Messages {
			fmt.Printf("line %d, column %d: %s\n", message.Line, message.Column, message.Text)
			fmt.Println("help:", message.Help)
		}
	}

	_, err = simulate(context.Background(), conflict)
	fmt.Println(errors.Is(err, ohmic.ErrSimulation), err)

	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	rows, err := simulate(ctx, endless)
	fmt.Println(errors.Is(err, ohmic.ErrStopped), errors.Is(err, context.DeadlineExceeded))
	fmt.Println("there are rows:", rows > 0)
}

// simulate counts the rows, also those before a failure.
func simulate(ctx context.Context, netlist string) (rows int, err error) {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		log.Fatal(err)
	}
	defer circuit.Close()
	results, err := circuit.Run(ctx, "", nil)
	// With these two errors there are results all the same. Closing nil does nothing.
	defer results.Close()
	if results == nil {
		return 0, err
	}
	point, failed := results.Point(0)
	if failed != nil {
		log.Fatal(failed)
	}
	analyses, failed := point.Analyses()
	if failed != nil {
		log.Fatal(failed)
	}
	for _, analysis := range analyses {
		tables, failed := analysis.Tables()
		if failed != nil {
			log.Fatal(failed)
		}
		for _, table := range tables {
			rows += table.Rows
		}
	}
	return rows, err
}
```

It prints:

```text
line 3, column 12: `1k5` is neither a number nor a parameter
help: write `1.5k`; a letter cannot stand for the decimal point
true ohmic: op: the circuit has no unique solution at `v2`
true true
there are rows: true
```

| `errors.Is(err, ...)` | When |
| --- | --- |
| `ohmic.ErrNetlist` | The text of a netlist, an analysis or a specification has errors. `Messages` of the `*ohmic.Error` has each with its place |
| `ohmic.ErrSimulation` | An analysis has no result, for example because it does not converge |
| `ohmic.ErrStopped` | The context ended. `context.Canceled`, `context.DeadlineExceeded` or your own cause is in the error, too |
| `ohmic.ErrNotFound` | There is no such signal or analysis, or a measurement has no value |
| `ohmic.ErrArgument` | A call makes no sense, as with a parameter that does not exist |
| `ohmic.ErrFile` | A file cannot be read or written |
| `ohmic.ErrBusy` | Another goroutine is using the live analysis |
| `ohmic.ErrClosed` | Something was used after its `Close` |
| `ohmic.ErrInternal` | Ohmic itself has a mistake. Please report it |

**After `ErrSimulation`, `ErrStopped` and `ErrFile` a run gives results beside the error**, with everything that was computed. `Err` of a point or an analysis says what failed there, and
wraps `ErrStopped` or `ErrSimulation`, too. An analysis that did not end has its rows, but no values of `.meas` and `.four`.

## Memory

- A `Circuit`, `Results`, a `Live` and a `Specification` hold memory that the garbage collector does not see. **Close them.** If you forget one, the runtime closes it after nobody can reach it any more, but it can take long
  until the collector runs, as it does not know how large these things are.
- **Every slice is a copy.** You can keep it after `Close`, change it, and pass it on. A view of the memory of the library would save the copy, but a program that uses it after `Close` would read freed memory, and nothing in
  Go can prevent that. The copy of 500,000 numbers takes about 1 ms, and their simulation 400 ms.
- After `Close` every call gives `ErrClosed`. You may close a circuit while it runs in another goroutine: the run goes on.
- What a specification or a layout gives is made of ordinary structs, which need no `Close`.

## Goroutines

- Several goroutines can use the same `Circuit`, `Results` and `Specification`. Their tests run with the race detector.
- A `Live` belongs to one goroutine at a time; a second one gets `ErrBusy`. A `Rows` belongs to one goroutine.
- `Progress` in the options is called in the goroutine that called `Run`. It may panic, which ends the run and comes out of `Run`. To stop a run from there, cancel its context.

## Why cgo, and what it costs

The simulator is written in Rust, and its [interface for C](c.md) is what Go can call in the same process. The other ways are to start the [program `ohmic`](other-languages.md) and read its JSON, or to ask its
[HTTP server](../guide/server.md). They need no C compiler, and a crash there does not end your program. But each call starts a process or sends texts, waveforms have to be written and parsed, and a circuit beside a controller is not possible.

The price of cgo:

- Compiling needs a C compiler and the library, and compiling for another system needs both for that system.
- A goroutine in a call occupies a thread of the system.
- If the memory runs out inside the library, the program ends.

Medians on one computer that also did other work, so they vary by a third from run to run:

| Task | Go | Python | C++ |
| --- | --- | --- | --- |
| Run a filter with `.op`: what every run costs | 94 µs | 87 µs | 84 µs |
| Read one value by its name | 2 µs | 0.8 µs | 0.6 µs |
| One slice of a live analysis | 82 µs | 80 µs | 72 µs |
| A rectifier with 500,008 rows, until `v(out)` is an array | 0.46 s | 0.44 s | 0.43 s |
| The same with the rows in blocks | 0.46 s | not there | not measured |

## Limits and safety

They are [those of the interface for C](c.md#limits-and-safety). Neither the time nor the memory of a simulation is limited, but a context with a deadline limits the time. A netlist can read every file that your program may read. So do not load
netlists of strangers in this way: the [HTTP server](../guide/server.md#what-a-netlist-may-do) is made for them.

## Versions

The package is a module of its own in the folder `go` of the repository, and may change with every version until 1.0. Go finds versions of such a module by tags with the name of the folder before them: `go/v0.6.0` is the version
`v0.6.0` of the package. **There is no such tag yet**, so `@main` or a commit names a version, as in `go get github.com/CyberdyneCorp/ohmic/go@main`.

To publish one, the owner of the repository tags the commit of a release a second time and pushes the tag:

```sh
git tag go/v0.6.0 v0.6.0
git push origin go/v0.6.0
```

The tag has to stay as it is, because the checksum database of Go remembers the content of each version.

## What is missing

- Compiled libraries, so that `go get` alone is enough.
- Value change dumps and the vectors of Verilog modules, which the Python package has.
- Rows of a sweep while they are computed, and the GPU. The [program](../guide/command-line.md) has them.
- A stop in the middle of finding devices or of comparing layouts.
- A test on Windows.
