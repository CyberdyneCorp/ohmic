# C and C++

The library `ohmic_capi` loads netlists, runs them and gives your program the results as arrays, without a copy of the numbers. It also checks specifications and compares layouts with their schematics. `ohmic.h` is for C99 and `ohmic.hpp` for
C++20. Both do what the [Python package](python.md) does, but for the points under [what is missing](#what-is-missing).

It is new. It has been tried on Linux with GCC, and the shared library on macOS by the automatic tests, but not on Windows. For iOS and iPadOS see [below](#on-macos-ios-and-ipados).

## Build it

There is no package yet. You need [Rust](https://rustup.rs) 1.88 or later and a copy of the repository:

```sh
git clone https://github.com/CyberdyneCorp/ohmic
cd ohmic
cargo build --locked --release -p ohmic-capi
```

This makes the shared library `target/release/libohmic_capi.so` and the static library `target/release/libohmic_capi.a`. On macOS the shared library is `libohmic_capi.dylib`. On
Windows it should be `ohmic_capi.dll`, which we have not tried. The headers are in `crates/ohmic-capi/include`.

### With a plain compiler

In the folder of the repository:

```sh
cc -Icrates/ohmic-capi/include program.c -o program -Ltarget/release -lohmic_capi -lm -Wl,-rpath,$PWD/target/release
c++ -std=c++20 -Icrates/ohmic-capi/include program.cpp -o program -Ltarget/release -lohmic_capi -Wl,-rpath,$PWD/target/release
```

`-rpath` writes into the program where the library is. Without it, name the folder in `LD_LIBRARY_PATH` or install the library.

### With CMake

```cmake
find_package(ohmic 0.6 CONFIG REQUIRED PATHS /path/to/ohmic/crates/ohmic-capi/cmake)
target_link_libraries(program PRIVATE ohmic::ohmic)
```

`ohmic::ohmic` is the shared library, and `ohmic::static` the static one, with which the program needs no library of Ohmic when it runs. If you moved the libraries, set
`OHMIC_LIBRARY_DIR` to their folder. The folder [examples/cmake](https://github.com/CyberdyneCorp/ohmic/tree/main/crates/ohmic-capi/examples/cmake) has a complete project.

### With pkg-config

```sh
export PKG_CONFIG_PATH=/path/to/ohmic/crates/ohmic-capi/pkgconfig
cc program.c -o program $(pkg-config --cflags --libs ohmic) -lm
```

As with a plain compiler, the program also has to find the library when it runs. The package `ohmic-static` in the same folder names the static library instead, which becomes a part of the program.

### On macOS, iOS and iPadOS

On a Mac with Apple silicon, Xcode and [Rust](https://rustup.rs), in the folder of the repository:

```sh
rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
tools/xcframework.sh
```

This makes `target/apple/Ohmic.xcframework`, which has the static library for macOS, for iOS and iPadOS, and for their simulator, each with the headers and a module map for Swift. Drag it into the
project in Xcode, and choose "Do Not Embed", as a static library becomes a part of the app. `tools/xcframework.sh --dry-run` only prints the commands. There is nothing ready-made to download.

| Target | Runs on | Folder of the library in `target` |
| --- | --- | --- |
| `aarch64-apple-darwin` | macOS 11.0 or later | `aarch64-apple-darwin/release` |
| `aarch64-apple-ios` | iOS 10.0 or later, and every iPadOS | `aarch64-apple-ios/release` |
| `aarch64-apple-ios-sim` | The simulator of iOS 14.0 or later, on Apple silicon | `aarch64-apple-ios-sim/release` |

These are the oldest versions that the files name. We have run nothing on such old systems, and nothing on an iPad. Intel Macs are left out.

- **The library needs no framework**, and no library but the one of the system, which every program has. `-lm` and `-lpthread` are allowed and do nothing. Programs with `ohmic.hpp` also need the C++ library.
- **With CMake**, `ohmic::static` works on macOS as above. For iOS, set `OHMIC_LIBRARY_DIR` to the folder in the table. The packages of pkg-config are for programs on the computer itself, and not for iOS.
- **Two static libraries written in Rust** in one app can have the same names inside. Then the linker refuses them; put both crates into one library.
- Another xcframework with a file `module.modulemap` directly in its headers can collide with this one in Xcode.
- The folder `target/apple/licences` has the [notices](#limits-and-safety) that have to stay with every copy, also inside an app.

In Swift, handles are `OpaquePointer?`, and the functions are those of `ohmic.h`:

```swift
// A capacitor charges through a resistor.
import Ohmic

let netlist = """
A capacitor charges through a resistor
V1 in  0   5
R1 in  out 1k
C1 out 0   1u ic=0
.tran 10u 5m uic
"""
var circuit: OpaquePointer?
var results: OpaquePointer?
guard ohmic_circuit_from_text(netlist, nil, &circuit, nil) == OHMIC_OK,
      ohmic_circuit_run(circuit, nil, nil, &results) == OHMIC_OK else {
    fatalError(String(cString: ohmic_error_text()))
}
let table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0)
var values: UnsafePointer<Double>?
var rows = 0
if ohmic_table_real(table, "v(out)", &values, &rows) == OHMIC_OK {
    // The numbers belong to the results, so an array copies them.
    let output = Array(UnsafeBufferPointer(start: values, count: rows))
    print("ends at \((output[rows - 1] * 1000).rounded() / 1000) V")
}
ohmic_results_free(results)
ohmic_circuit_free(circuit)
```

It prints `ends at 4.966 V`.

An app on iPadOS should also know this:

- The folder that a program runs in is not that of the app. So give whole paths: that of a netlist in the bundle or in the documents, or for a text the `path` of `ohmic_load_options`. `.include` and `.hdl` are relative to it.
- A model in Verilog-A is a file for `.hdl`. It cannot be given as a text, so write it into a folder of the app first. Ohmic reads its source and [makes no machine code](#in-a-program-that-owns-the-process) of it.
- Call Ohmic from a thread that is not the main one, as a call returns when the work is done. 512 KiB of stack, the usual size there, are enough.
- Files that the user has chosen outside of the app need `startAccessingSecurityScopedResource` around the call.

What has been tried: the three libraries were compiled on Linux, and their symbols and versions looked at. The automatic tests on macOS make the xcframework, run the examples of this page and the program in Swift with the static
library, link a program for iOS, and run one in the simulator: an RC circuit, and a circuit with a model in Verilog-A. Look at the job `apple` of the
[latest run](https://github.com/CyberdyneCorp/ohmic/actions/workflows/ci.yml) to see whether they pass.

## A first program

```c
/* A capacitor charges through a resistor. The answer is known: v = 5 V * (1 - exp(-t / RC)). */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#include "ohmic.h"

static const char NETLIST[] =
    "A capacitor charges through a resistor\n"
    ".param r=1k\n"
    "V1 in  0   5\n"
    "R1 in  out {r}\n"
    "C1 out 0   1u ic=0\n"
    ".tran 10u 5m uic\n"
    ".meas tran half when v(out)=2.5\n"
    ".end\n";

/* Ends the program with the last error if a call failed. */
static void check(ohmic_status status) {
    if (status != OHMIC_OK) {
        fprintf(stderr, "%s: %s\n", ohmic_status_name(status), ohmic_error_text());
        exit(1);
    }
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    check(ohmic_circuit_from_text(NETLIST, NULL, &circuit, NULL));
    check(ohmic_circuit_run(circuit, NULL, NULL, &results));

    /* The arrays belong to the results. Nothing is copied. */
    const ohmic_analysis *tran = ohmic_results_analysis_named(results, 0, "tran");
    const ohmic_table *table = ohmic_analysis_table(tran, 0);
    const double *time = NULL;
    const double *output = NULL;
    size_t rows = 0;
    check(ohmic_table_scale(table, &time, &rows));
    check(ohmic_table_real(table, "v(out)", &output, &rows));

    double largest = 0;
    for (size_t row = 0; row < rows; ++row) {
        double exact = 5 * (1 - exp(-time[row] / 1e-3));
        largest = fmax(largest, fabs(output[row] - exact));
    }
    double half = 0;
    check(ohmic_analysis_measurement_named(tran, "half", &half));
    printf("%s\n", ohmic_circuit_title(circuit));
    printf("ends at %.3f %s\n", output[rows - 1], ohmic_table_unit(table, "v(out)"));
    printf("half after %.0f us\n", half * 1e6);
    printf("off by less than 1 mV: %s\n", largest < 1e-3 ? "yes" : "no");

    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
    return 0;
}
```

It prints:

```text
A capacitor charges through a resistor
ends at 4.966 V
half after 693 us
off by less than 1 mV: yes
```

- `ohmic_circuit_from_text` reads a netlist, whose first line is the title. `ohmic_circuit_from_file` takes a path, also that of a schematic of KiCad (`.kicad_sch`).
- `ohmic_circuit_run` runs every analysis of the netlist, or those in its second argument, such as `".tran 10u 5m"` or `"tran"`.
- The solver chooses the time steps, so each row has its own time.
- Every function that can fail returns a status. After an error, `ohmic_error_text()` has a sentence about it.

Every program on this page is complete. The tests of Ohmic compile and run each one.

## Who owns what

| You get | It ends |
| --- | --- |
| A circuit, results, messages, a live analysis, a stop handle, a specification and what it finds, a comparison, an extraction | When you free it with the function of its kind |
| An analysis, a table, the messages of results | With its results |
| Records, which are structs such as `ohmic_verification_data` | With the object that you asked for them |
| Texts and arrays of numbers | With the object that you asked for them |

What you pass is copied. Results do not need the circuit any more. Freeing `NULL` does nothing.

Handles such as `ohmic_circuit *` are not addresses. One that is null, was freed or is of another kind gives an error and does no harm. But an array that you read after its results were
freed is a mistake that nothing can catch, as with every library in C. The header lists all such mistakes.

## Sweeps and complex numbers in C++

The classes of `ohmic.hpp` free what they own. They can be moved but not copied. Every error is an exception of the type `ohmic::Error`. Numbers come as `std::span`.

```cpp
// The power in a load, for many loads at once, and a filter with complex results.
#include <algorithm>
#include <cmath>
#include <complex>
#include <iomanip>
#include <iostream>
#include <span>
#include <vector>

#include "ohmic.hpp"

int main() {
    const auto circuit = ohmic::Circuit::from_text(R"(Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
)");

    std::vector<double> loads;
    for (int load = 10; load <= 100; load += 10) {
        loads.push_back(load);
    }
    const auto results = circuit.sweep({{"load", loads}, {"supply", {5, 10}}});
    std::size_t best = 0;
    double most = 0;
    for (std::size_t point = 0; point < results.size(); ++point) {
        const double power = results.analysis("op", point).measurement("power");
        if (power > most) {
            most = power;
            best = point;
        }
    }
    std::cout << results.size() << " points, most power " << most << " W at";
    for (const auto &[name, value] : results.values(best)) {
        std::cout << ' ' << name << '=' << value;
    }
    std::cout << '\n';

    const auto filter = ohmic::Circuit::from_text(R"(A filter with a cutoff near 159 Hz
V1 in  0   ac 1
R1 in  out 1k
C1 out 0   1u
)");
    const auto response = filter.run(".ac dec 100 1 100k");
    const auto ac = response.analysis("ac");
    const auto frequency = ac.scale();
    const std::span<const std::complex<double>> output = ac.complex("v(out)");
    const auto below = std::ranges::find_if(
        output, [](std::complex<double> value) { return std::abs(value) < std::sqrt(0.5); });
    const auto cutoff = static_cast<std::size_t>(below - output.begin());
    std::cout << std::fixed << std::setprecision(1) << "3 dB below at " << frequency[cutoff]
              << " Hz, " << ac.real("vdb(out)").back() << " dB at the end\n";
}
```

It prints:

```text
20 points, most power 0.5 W at load=50 supply=10
3 dB below at 162.2 Hz, -56.0 dB at the end
```

A sweep uses all cores, or as many threads as `jobs` in `ohmic::RunOptions` says. `ohmic::limit_threads` sets [the most for all calls](#in-a-program-that-owns-the-process). The first axis varies fastest. `sweep_points` takes a list of points instead, such as random ones. Values
are named as parameters (`load`) or as values of devices (`r2[r]`). In C, the functions are `ohmic_circuit_sweep` and `ohmic_circuit_sweep_points`.

An analysis usually has one table. `.noise` and some others have several: choose one with `table("integrated noise")` or `table_with("onoise_spectrum")`.

A complex array of C has the real and the imaginary part of each row side by side, as `double complex` of C99 has them.

## A circuit beside a control loop

`ohmic_circuit_live` begins a transient analysis that waits for your program. Sources written with `external` follow what the program says. This is what
[running step by step](running.md#step-by-step-beside-another-program) describes for Rust.

```c
/* A circuit beside a control loop: the program looks at a capacitor once in a millisecond, and turns its
 * pin on below 2.5 V. */
#include <stdio.h>
#include <stdlib.h>

#include "ohmic.h"

static const char NETLIST[] =
    "A program charges a capacitor\n"
    "Vpin pin 0   external rser=30\n"
    "R1   pin out 10k\n"
    "C1   out 0   1u\n"
    "R2   out 0   100k\n"
    ".end\n";

/* How long the pin takes to change its level. */
static const double EDGE = 1e-6;

static void check(ohmic_status status) {
    if (status != OHMIC_OK) {
        fprintf(stderr, "%s: %s\n", ohmic_status_name(status), ohmic_error_text());
        exit(1);
    }
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_live *live = NULL;
    check(ohmic_circuit_from_text(NETLIST, NULL, &circuit, NULL));
    /* An hour surely suffices. */
    check(ohmic_circuit_live(circuit, ".tran 100u 3600", NULL, &live, NULL));

    double level = 0;
    double output = 0;
    double lowest = 5;
    double highest = 0;
    for (int millisecond = 1; millisecond <= 200; ++millisecond) {
        double now = 0;
        check(ohmic_live_time(live, &now));
        check(ohmic_live_value(live, "v(out)", &output));
        double wanted = output < 2.5 ? 5 : 0;
        if (wanted != level) {
            ohmic_point edge[] = {{now, level}, {now + EDGE, wanted}};
            check(ohmic_live_drive(live, "vpin", edge, 2));
            level = wanted;
        }

        ohmic_results *slice = NULL;
        check(ohmic_live_go_on(live, millisecond * 1e-3, NULL, &slice));
        const ohmic_table *table = ohmic_analysis_table(ohmic_results_analysis(slice, 0, 0), 0);
        const double *values = NULL;
        size_t rows = 0;
        check(ohmic_table_real(table, "v(out)", &values, &rows));
        for (size_t row = 0; row < rows && millisecond > 20; ++row) {
            lowest = values[row] < lowest ? values[row] : lowest;
            highest = values[row] > highest ? values[row] : highest;
        }
        ohmic_results_free(slice);
    }
    printf("between %.2f V and %.2f V\n", lowest, highest);

    ohmic_live_free(live);
    ohmic_circuit_free(circuit);
    return 0;
}
```

It prints:

```text
between 2.24 V and 2.71 V
```

`ohmic_live_go_on` ends exactly at the time that you name, and its results have only the rows since the last call. `ohmic_live_set_resistance` changes the resistance in series with a source;
`INFINITY` makes an input of an output pin. `.meas`, `.four` and values such as `@m1[gm]` are not computed for slices. In C++ the class is `ohmic::Live`.

## Rows while they are computed

`ohmic_circuit_run_rows` runs analyses like `ohmic_circuit_run`, and calls your function with new rows meanwhile:

```c
/* Follows an oscillation while it is computed, and ends the run once it has died away. */
#include <math.h>
#include <stdio.h>
#include <string.h>

#include "ohmic.h"

/* It would run for 10 s, with a row at least every 10 us. */
static const char TANK[] =
    "A tank circuit\n"
    "L1 a 0 1m ic=0\n"
    "C1 a 0 1u ic=1\n"
    "R1 a 0 1k\n"
    ".tran 10u 10 uic\n";

struct follower {
    size_t column;
    size_t rows;
    double last_time;
    double last_large;
};

/* Ohmic calls this in the thread that called ohmic_circuit_run_rows. */
static int32_t follow(const ohmic_rows *rows, void *user) {
    struct follower *self = user;
    if (rows->event == OHMIC_ROWS_BEGIN) {
        for (size_t signal = 0; signal < rows->signal_count; ++signal) {
            if (strcmp(rows->signals[signal], "v(a)") == 0) {
                self->column = signal;
            }
        }
    }
    for (size_t row = 0; row < rows->count; ++row) {
        const double *values = rows->values + row * rows->signal_count;
        self->last_time = values[0];
        if (fabs(values[self->column]) > 0.01) {
            self->last_large = values[0];
        }
    }
    self->rows += rows->count;
    /* Any answer but 0 ends the run. */
    return self->last_time > self->last_large + 2e-3;
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    struct follower self = {0};
    ohmic_rows_options rows = {0};
    rows.size = sizeof rows;
    rows.function = follow;
    rows.user = &self;
    rows.block_rows = 100;

    ohmic_circuit_from_text(TANK, NULL, &circuit, NULL);
    ohmic_status status = ohmic_circuit_run_rows(circuit, NULL, NULL, &rows, &results);
    printf("%s\n", ohmic_status_name(status));
    printf("below 10 mV after about %.0f ms\n", 1e3 * self.last_large);

    /* The rows until then are there, as after any other run. */
    const double *time = NULL;
    size_t count = 0;
    const ohmic_table *table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0);
    if (ohmic_table_scale(table, &time, &count) == OHMIC_OK) {
        printf("all rows are in the results: %s\n", count >= self.rows ? "yes" : "no");
        printf("the run was ended early: %s\n", time[count - 1] < 1 ? "yes" : "no");
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
    return status == OHMIC_STOPPED ? 0 : 1;
}
```

It prints:

```text
stopped
below 10 mV after about 9 ms
all rows are in the results: yes
the run was ended early: yes
```

- The function gets three kinds of news: a table begins, with the names and units of its signals; more rows; the table is complete. The last one does not come after a stop or an error.
- Ohmic calls it **in the thread that called**, like the function for progress and never at the same time. The simulation goes on in another thread, and waits if several blocks are not taken yet.
- It may call every function of Ohmic, also to run another analysis or to free the circuit. It has to return in the ordinary way, without `longjmp` and without an exception. In C++,
  `circuit.run_rows()` takes a function that returns `false` to stop, and an exception from it comes out of `run_rows()`.
- The arrays are valid until it returns. Copy what you need later.
- Blocks come about 20 times each second, or as soon as one is full. `block_rows` sets the most rows of a block.
- After a stop the results have all rows that were computed, which can be a few more than your function got.

Three more settings:

| Setting | Meaning |
| --- | --- |
| `signals` of `ohmic_run_options` | The signals for the function, the file and the results. Without it they have all: unlike in files of the program, `.save` and `.print` of the netlist leave none out |
| `raw_path` of `ohmic_rows_options` | A raw file that gets the rows, as with `ohmic run -o`. `raw_ascii` writes its numbers as text. A file that the circuit was read from is never replaced |
| `discard` of `ohmic_rows_options` | `1` leaves the tables out of the results. The values of `.meas` and `.four` are still there, but not after a stop, as they need the whole analysis |

With `discard` the memory does not depend on the length of the run. A program that wrote a raw file with 0.2, 2 and 10 million rows of 4 numbers needed 11 MB each time, and the last file
has 320 MB. With the rows in the results it needed 17, 73 and 323 MB. But the signals that `.meas` and `.four` read do stay in memory until the end.

This is for one point at a time: a netlist with `.step` is refused.

## Limits, tolerances and faults

A [specification](../guide/specifications.md) says what a circuit must do. From C you can do with it what the commands `verify`, `optimize`, `rank` and `faults` do:

```c
/* Does a regulator keep its limits, which part matters most, and what if one fails?
 * Run it in the main folder of Ohmic. */
#include <math.h>
#include <stdio.h>

#include "ohmic.h"

/* Prints the error if there is one. */
static int failed(ohmic_status status) {
    if (status != OHMIC_OK) {
        printf("%s: %s\n", ohmic_status_name(status), ohmic_error_text());
    }
    return status != OHMIC_OK;
}

static void print_limits(const ohmic_verification_data *found) {
    for (size_t index = 0; index < found->limit_count; ++index) {
        const ohmic_limit_result *result = found->limits[index];
        const ohmic_limit *limit = result->limit;
        const ohmic_finding *worst = result->worst;
        printf("%s: %s, at worst %.3g %s under condition %zu\n", limit->measurement,
               result->verdict == OHMIC_PASS ? "pass" : "missed", worst->value, limit->unit,
               worst->condition);
    }
}

static void print_parts(const ohmic_ranking_data *found) {
    const ohmic_ranked *level = found->measurements[0];
    const ohmic_effects *effects = level->conditions[0];
    /* The largest come first. */
    for (size_t index = 0; index < 3 && index < effects->effect_count; ++index) {
        const ohmic_effect *effect = effects->effects[index];
        printf("%s moves the %s by %.0f mV\n", effect->part->name, level->measurement,
               1e3 * fabs(effect->up));
    }
    if (level->tighten_first != NULL) {
        printf("tighten %s first\n", level->tighten_first->name);
    }
}

static void print_faults(const ohmic_fault_report_data *found) {
    size_t kept = 0;
    for (size_t index = 0; index < found->fault_count; ++index) {
        kept += found->faults[index]->outcome == OHMIC_FAULT_KEPT;
    }
    printf("%zu of %zu faults do no harm\n", kept, found->fault_count);
    /* The worst comes first. */
    const ohmic_fault *worst = found->faults[0];
    printf("the worst is %s %s", worst->part, worst->fault);
    if (worst->missed_count > 0) {
        printf(", where %s is %.3g %s", worst->missed[0]->limit->measurement,
               worst->missed[0]->finding->value, worst->missed[0]->limit->unit);
    }
    printf("\n");
}

int main(void) {
    const char *path = "examples/what_if/regulator.spec";
    ohmic_specification *specification = NULL;
    ohmic_verification *verification = NULL;
    ohmic_ranking *ranking = NULL;
    ohmic_fault_report *report = NULL;
    int result = 1;

    if (!failed(ohmic_specification_from_file(path, NULL, &specification, NULL)) &&
        !failed(ohmic_specification_verify(specification, NULL, &verification)) &&
        !failed(ohmic_specification_rank(specification, NULL, &ranking)) &&
        !failed(ohmic_specification_faults(specification, NULL, &report))) {
        print_limits(ohmic_verification_data_of(verification));
        print_parts(ohmic_ranking_data_of(ranking));
        print_faults(ohmic_fault_report_data_of(report));
        result = 0;
    }

    ohmic_fault_report_free(report);
    ohmic_ranking_free(ranking);
    ohmic_verification_free(verification);
    ohmic_specification_free(specification);
    return result;
}
```

It prints:

```text
level: pass, at worst 3.31 V under condition 2
dip: pass, at worst 3.3 V under condition 1
peak: pass, at worst 3.32 V under condition 2
current: pass, at worst -0.303 A under condition 1
vref moves the level by 50 mV
r2 moves the level by 8 mV
r1 moves the level by 8 mV
tighten vref first
11 of 36 faults do no harm
the worst is c2 short, where current is -1.5e+03 A
```

| Function | The same as | Gives |
| --- | --- | --- |
| `ohmic_specification_verify` | [`ohmic verify`](../guide/specifications.md) | `ohmic_verification_data` |
| `ohmic_specification_optimize` | [`ohmic optimize`](../guide/optimization.md) | The same, with what was found in `optimum` |
| `ohmic_specification_rank` | [`ohmic rank`](../guide/what-if.md) | `ohmic_ranking_data` |
| `ohmic_specification_faults` | [`ohmic faults`](../guide/what-if.md) | `ohmic_fault_report_data` |

- The results are **records**: one struct with numbers, texts and arrays of pointers to more structs. Nothing is copied. Read them through the pointers and do not copy the structs, as later
  versions can add members at their ends.
- A missing number is `NAN`, and a missing text or struct is `NULL`. A `reason` beside a number says why there is none.
- Conditions and samples count from 1, as on the command line. 0 means none, and in `ohmic_verify_options` all.
- `json` is the document that the command writes with `--json`, with the same bits in every number.
- A limit that is missed is no error: the status is `OHMIC_OK`, and `verdict` tells.
- After a stop the status is `OHMIC_STOPPED`, and the results are there all the same. They have `interrupted` set and tell what was finished.
- In C++ an `ohmic::Specification` has `verify()`, `optimize()`, `rank()` and `faults()`. `->` reads the struct, and `ohmic::list(found->limits, found->limit_count)` goes through an array.

## A layout and its schematic

`ohmic_compare` does what [`ohmic lvs`](../guide/lvs.md) does. Run this program in the folder of the repository:

```c
/* Compares a layout with two schematics. Run it in the main folder of Ohmic. */
#include <stdio.h>

#include "ohmic.h"

static void print_messages(const ohmic_messages *messages) {
    for (size_t index = 0; index < ohmic_messages_count(messages); ++index) {
        printf("  %s\n", ohmic_messages_full(messages, index));
    }
}

static void print_differences(const ohmic_comparison_data *found) {
    printf("  nets: %zu in the layout, %zu in the schematic\n", found->nets[0], found->nets[1]);
    for (size_t index = 0; index < found->class_count; ++index) {
        const ohmic_device_class *one = found->classes[index];
        printf("  %s: %zu and %zu\n", one->name, one->devices[0], one->devices[1]);
    }
    for (size_t index = 0; index < found->size_count; ++index) {
        const ohmic_size_difference *one = found->sizes[index];
        printf("  %s of %s is %g, and of %s %g\n", one->size, one->devices[0], one->numbers[0],
               one->devices[1], one->numbers[1]);
    }
    for (size_t index = 0; index < found->lonely_in_schematic_count; ++index) {
        printf("  only in the schematic: %s\n", found->lonely_in_schematic[index]->name);
    }
    for (size_t index = 0; index < found->lonely_in_layout_count; ++index) {
        printf("  only in the layout: %s\n", found->lonely_in_layout[index]->name);
    }
}

static int compare(const char *layout_path, const char *schematic_path) {
    ohmic_input layout = {0};
    layout.size = sizeof layout;
    layout.path = layout_path;
    ohmic_input schematic = {0};
    schematic.size = sizeof schematic;
    schematic.path = schematic_path;
    ohmic_layout_options options = {0};
    options.size = sizeof options;
    options.process = "sky130";

    ohmic_comparison *comparison = NULL;
    ohmic_messages *messages = NULL;
    ohmic_status status = ohmic_compare(&layout, &schematic, &options, &comparison, &messages);
    printf("%s: ", schematic_path);
    if (status == OHMIC_OK) {
        const ohmic_comparison_data *found = ohmic_comparison_data_of(comparison);
        printf("%s\n", found->verdict == OHMIC_MATCH ? "match" : "mismatch");
        print_differences(found);
    } else {
        printf("%s\n", ohmic_error_text());
    }
    /* Also warnings about a comparison that worked. */
    print_messages(messages);
    ohmic_messages_free(messages);
    ohmic_comparison_free(comparison);
    return status == OHMIC_OK;
}

int main(void) {
    const char *layout = "examples/lvs/inverter.gds";
    int good = compare(layout, "examples/lvs/inverter.spice");
    good &= compare(layout, "examples/lvs/inverter_open.spice");
    return good ? 0 : 1;
}
```

It prints:

```text
examples/lvs/inverter.spice: match
  nets: 4 in the layout, 4 in the schematic
  sky130_fd_pr__nfet_01v8: 1 and 1
  sky130_fd_pr__pfet_01v8_hvt: 1 and 1
examples/lvs/inverter_open.spice: mismatch
  nets: 4 in the layout, 5 in the schematic
  sky130_fd_pr__nfet_01v8: 1 and 1
  sky130_fd_pr__pfet_01v8_hvt: 1 and 2
  only in the schematic: x1
```

- The first input is a layout in GDSII or OASIS, for which `process` must be given, or a netlist that a program extracted from one. The second is a netlist in SPICE or [Verilog](../guide/lvs.md#schematics-in-verilog), or a schematic of KiCad.
- Instead of a path, `data` and `data_size` give the content from memory. `cell` names a cell or a subcircuit.
- `joined`, `choices`, `rules`, `libraries`, `dialect` and `flat` are the options `--join`, `--option`, `--rules`, `--library`, `--dialect` and `--flat` of the command. `rules_text` takes rules from memory.
- `black_boxes` names cells whose inside is not read, as `--black-box` does: [what this means](../guide/lvs.md#cells-as-black-boxes).
- **A mismatch is no error.** `verdict` is `OHMIC_MATCH`, `OHMIC_MISMATCH`, or `OHMIC_MATCH_UNDECIDED`, which counts as a mismatch. If nothing could be compared, there is an error, and the
  messages say why.
- `compared_once` names the [cells that were compared once](../guide/lvs.md#cells-that-repeat) for all their calls, and how often each side calls them.
- **Read the messages after a match, too.** They have everything that is only a warning on the command line, such as a device that is not connected. `warning_count` tells how many there are, and
  `ohmic lvs --strict` refuses a comparison that has any. Those about a layout can have a place in micrometres: `ohmic_messages_position`.
- Read `not_checked` after a match: it names [what the verdict does not cover](../guide/lvs.md#what-was-not-checked), such as the inside of a black box.
- Also read `not_compared` of each device class: these sizes are in a netlist, but were not compared.
- A stop takes effect between the steps: reading, finding the devices, comparing. So it can take a while: finding the 81,205 devices of a
  processor in SKY130 (9 MB of GDSII) takes 3.5 s, in which nothing stops it. There is no result then.

`ohmic_extract` gives the circuit of a layout alone: its nets, pins and devices, and the netlist that `ohmic extract` writes. Its `not_checked` names the black boxes and what could not be told about them. After `ohmic_compare` of a layout the same is in `extraction`.

## Errors and messages

```c
/* Mistakes in a netlist, in a call and in a circuit. None of them ends the program. */
#include <stdio.h>

#include "ohmic.h"

static const char MISTAKE[] =
    "A netlist with a mistake\n"
    "V1 in  0   5\n"
    "R1 in  out 1k5\n"
    "R2 out 0   1k\n"
    ".op\n";

static const char CONFLICT[] =
    "Two sources disagree about one node\n"
    "V1 a 0 1\n"
    "V2 a 0 2\n"
    "R1 a 0 1k\n"
    ".op\n";

static void mistake_in_the_netlist(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_messages *messages = NULL;
    ohmic_load_options options = {0};
    options.size = sizeof options;
    options.path = "mistake.cir";

    ohmic_status status = ohmic_circuit_from_text(MISTAKE, &options, &circuit, &messages);
    printf("%s, circuit is %s\n", ohmic_status_name(status), circuit == NULL ? "null" : "there");
    for (size_t index = 0; index < ohmic_messages_count(messages); ++index) {
        if (ohmic_messages_severity(messages, index) == OHMIC_ERROR) {
            printf("line %zu, column %zu: %s\n", ohmic_messages_line(messages, index),
                   ohmic_messages_column(messages, index), ohmic_messages_text(messages, index));
            printf("help: %s\n", ohmic_messages_help(messages, index));
        }
    }
    ohmic_messages_free(messages);
}

static void mistakes_in_calls(void) {
    ohmic_results *results = NULL;
    printf("%s: ", ohmic_status_name(ohmic_circuit_run(NULL, NULL, NULL, &results)));
    printf("%s\n", ohmic_error_text());

    ohmic_circuit *circuit = NULL;
    ohmic_circuit_from_text(CONFLICT, NULL, &circuit, NULL);
    ohmic_circuit_free(circuit);
    printf("%s: ", ohmic_status_name(ohmic_circuit_run(circuit, NULL, NULL, &results)));
    printf("%s\n", ohmic_error_text());
}

static void circuit_without_an_answer(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    ohmic_circuit_from_text(CONFLICT, NULL, &circuit, NULL);
    ohmic_status status = ohmic_circuit_run(circuit, NULL, NULL, &results);
    printf("%s: %s\n", ohmic_status_name(status), ohmic_error_text());

    /* The results are there all the same, with what worked. */
    const ohmic_analysis *op = ohmic_results_analysis(results, 0, 0);
    printf("%s: %s\n", ohmic_analysis_name(op), ohmic_analysis_error(op));
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

int main(void) {
    mistake_in_the_netlist();
    mistakes_in_calls();
    circuit_without_an_answer();
    return 0;
}
```

It prints:

```text
netlist, circuit is null
line 3, column 12: `1k5` is neither a number nor a parameter
help: write `1.5k`; a letter cannot stand for the decimal point
argument: the circuit is null
argument: the circuit was freed, or never was one
simulation: op: the circuit has no unique solution at `v2`
op: the circuit has no unique solution at `v2`
```

Warnings about a netlist come in the same list when the circuit loads. Warnings about results, such as a signal that does not exist, are in `ohmic_results_messages`.

After `OHMIC_SIMULATION` and `OHMIC_STOPPED` a run still gives results: the analyses that worked, and the rows up to the end of the others. Only after a stop that
came before the first analysis there are none. In C++ they are in `error.results()`, and the messages about a netlist in `error.messages()`.

## Threads, progress and stopping

```cpp
// Two circuits on two threads, and a third that another thread stops.
#include <chrono>
#include <exception>
#include <iostream>
#include <string>
#include <thread>

#include "ohmic.hpp"

namespace {

// The voltage of a capacitor after 1 ms.
double charged(double resistance) {
    auto circuit = ohmic::Circuit::from_text(R"(A capacitor charges
.param r=1k
V1 in  0   5
R1 in  out {r}
C1 out 0   1u ic=0
.tran 1u 1m uic
)",
                                             {.parameters = {{"r", resistance}}});
    const auto results = circuit.run();
    return results.analysis("tran").real("v(out)").back();
}

// Ten seconds in steps of a nanosecond would take very long.
void endless(const ohmic::Stop &stop) {
    const auto circuit = ohmic::Circuit::from_text(R"(Endless
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
)");
    try {
        circuit.run("", {.stop = &stop});
        std::cout << "it has an end\n";
    } catch (const ohmic::Error &error) {
        const bool is_stopped = error.status() == ohmic::Status::stopped;
        // There are no results if the stop came before the analysis began.
        const bool has_rows =
            error.results() && !error.results()->analysis("tran").scale().empty();
        std::cout << (is_stopped ? "stopped" : error.what()) << (has_rows ? " with" : " without")
                  << " rows\n";
    }
}

}  // namespace

int main() {
    double first = 0;
    double second = 0;
    std::thread one([&] { first = charged(1e3); });
    std::thread two([&] { second = charged(2e3); });
    one.join();
    two.join();
    std::cout.precision(3);
    std::cout << first << " V and " << second << " V\n";

    const ohmic::Stop stop;
    std::thread simulation([&] { endless(stop); });
    std::this_thread::sleep_for(std::chrono::milliseconds(200));
    stop.request();
    simulation.join();

    try {
        ohmic::Circuit::from_text("Endless\nV1 a 0 sin(0 1 1meg)\nR1 a 0 1k\n")
            .run(".tran 1n 10", {.progress = [](double) { throw std::string("enough"); }});
    } catch (const std::string &reason) {
        std::cout << "the progress function said: " << reason << '\n';
    }
}
```

It prints:

```text
3.16 V and 1.97 V
stopped with rows
the progress function said: enough
```

- Every function can be called from every thread. Several threads can use the same circuit and the same results. Only a live analysis belongs to one thread at a time; a second one gets
  `OHMIC_BUSY`.
- The function for progress runs in the thread that called, at most 20 times each second, and gets the part that is done, from 0 to 1. In C it stops the run by returning something other than 0. An
  exception from it stops a run in C++, and must not leave it in C.
- A stop handle stays stopped. Take a new one for the next run.

## In a program that owns the process

What a library may do in an app differs from what a program of its own may do. This holds on every system, but for the points that name one:

| Question | Answer |
| --- | --- |
| Does it end the process? | It never calls `exit`. A mistake in Ohmic (a panic in Rust) becomes `OHMIC_INTERNAL`, after a line on the standard error output. See below for what remains |
| Which threads does it start? | One for each call that calculates, and as many as `jobs` and `ohmic_limit_threads` allow beside it |
| How much stack does it need? | 512 KiB of the thread that calls. Its own threads have 8 MiB each, of which the system only provides what is used. Those that stay after a call without a limit, see below, have 2 MiB, and never read a netlist |
| Does it make machine code? | No. Models in Verilog-A and modules in Verilog are translated into lists of instructions for an interpreter in the library |
| Does it load code? | No. Compiled models (`.osdi`) are [never loaded](../guide/verilog-a.md#compiled-models), and other programs never started |
| Which files does it write? | Only `raw_path`. There are no temporary files |
| Which files does it read? | Those that you name, and those that a netlist, a schematic, a specification or rules name in turn. Nothing in the home folder, and no `.spiceinit`. On Linux also how many cores the process may use, in `/proc` and `/sys` |
| Which variables of the environment does it read? | `$NAME` in the names of files of a netlist. Without `jobs` and a limit also `RAYON_NUM_THREADS`, which then is the number of threads. `RUST_BACKTRACE` after a panic, and `RUST_MIN_STACK` |
| Does it handle signals? | No |

**What can still end the process:**

- **No memory left.** The library of Rust calls `abort` then, and nothing can catch that. iOS ends an app even earlier, when it has used its share. Long runs need less with `signals`, `discard` or `raw_path`.
- **A panic while another panic is handled**, or in a build with `panic = "abort"`. We know of no such case.
- **A stack overflow.** Everything that can nest has a limit, and what lies deeper is an error. The deepest netlists, expressions and models that we could think of need less than 1 MiB in a release build, and 4.2 MiB in a debug build.

**Threads.** `ohmic_limit_threads(2)` lets at most two threads calculate for each call in the whole program, whatever `jobs` says; `0` takes the limit away. Results do not depend on it. One more
thread waits for them, and so does the one that called. Calls at the same time have their threads each, so a program that wants two threads in all makes one call after the other. With a limit, all threads end with their call or a moment after it.
Without one, those for layouts and for live analyses of large circuits stay and sleep. Starting the thread of a call takes about 20 µs (Linux, with 8 MiB of stack as with 512 KiB).

**Machine code.** iOS refuses programs that make some, so this promise must stay true. It would end if the library got a compiler for models, loaded `.osdi` files, or calculated on a GPU, whose
driver compiles shaders. The [program](../guide/command-line.md) can use a GPU, and the library does not have that part. A test fails if such a crate becomes a part of it, and another looks for the functions of the system that this would
need.

## Versions

The interface may change with every version until 1.0. `ohmic_abi_version()` has a number that changes when a compiled program cannot use the library any more. Compare it with
`OHMIC_ABI_VERSION` of the header; `ohmic.hpp` does that when it loads a circuit. The number stays when something is added: functions, members at the end of structs, or numbers in an `enum`. So
programs that were compiled with 0.5.0 run with this library, and the number is still 1. With an earlier library than the one that a program was made for, the system does not find the new functions. Structs with options begin with their size: set `size` to `sizeof` of the struct and everything else that
you do not need to 0.

## Limits and safety

The limits are those of the command line. They catch mistakes and do not protect against strangers:

- A netlist has at most 5,000,000 statements, 5,000,000 elements, 2,000,000 instances of subcircuits and 100,000 includes. A file has at most 256 MiB, and a sweep at most
  1,000,000 points.
- Neither the time nor the memory of a simulation is limited. If the memory runs out, [the program ends](#in-a-program-that-owns-the-process).
- Names of files can have variables of the environment, such as `$PDK_ROOT`. For `pre_osdi` and `.osdi` the library reads the [Verilog-A source](../guide/verilog-a.md#compiled-models) of the model. It does not tell which file that was, as the command line does.
- A netlist can read any file that your program may read, with `.include`, `.lib` and `.hdl`. This is the default of all interfaces, and cannot be changed here. It cannot write files or start
  programs: only `raw_path` writes a file, and that is yours.
- `.control` scripts are not run.

So do not load netlists of strangers in this way. The [HTTP server](../guide/server.md#what-a-netlist-may-do) is made for them.

A library that you pass on contains models from others, whose [notices](https://github.com/CyberdyneCorp/ohmic/blob/main/crates/ohmic-capi/THIRD-PARTY.md) have to stay with every copy.

## What is missing

- Value change dumps and the vectors of Verilog modules, which the Python package has.
- Rows of a sweep while they are computed, and the GPU. The [program](../guide/command-line.md) has them.
- What models write with `$strobe` during `verify`, `optimize`, `rank` and `faults`.
- A stop in the middle of finding devices or of comparing, and the places of the devices in a layout.
- Compiled packages, and a test on Windows or on an iPad.
- A library in place of `libngspice`. The functions here have other names and another order of calls, so KiCad and other programs made for ngspice cannot use it.
