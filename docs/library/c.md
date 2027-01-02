# C and C++

The library `ohmic_capi` loads netlists, runs them and gives your program the results as arrays, without a copy of the numbers. `ohmic.h` is for C99 and `ohmic.hpp` for
C++20. Both do what the [Python package](python.md) does, but for the points under [what is missing](#what-is-missing).

It is new. It has been tried on Linux with GCC, and the shared library on macOS by the automatic tests, but not on Windows.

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
find_package(ohmic 0.4 CONFIG REQUIRED PATHS /path/to/ohmic/crates/ohmic-capi/cmake)
target_link_libraries(program PRIVATE ohmic::ohmic)
```

`ohmic::ohmic` is the shared library, and `ohmic::static` the static one, with which the program needs no library of Ohmic when it runs. If you moved the libraries, set
`OHMIC_LIBRARY_DIR` to their folder. The folder [examples/cmake](https://github.com/CyberdyneCorp/ohmic/tree/main/crates/ohmic-capi/examples/cmake) has a complete project.

### With pkg-config

```sh
export PKG_CONFIG_PATH=/path/to/ohmic/crates/ohmic-capi/pkgconfig
cc program.c -o program $(pkg-config --cflags --libs ohmic) -lm
```

As with a plain compiler, the program also has to find the library when it runs.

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
| A circuit, results, messages, a live analysis, a stop handle | When you free it with the function of its kind |
| An analysis, a table, the messages of results | With its results |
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

A sweep uses all cores, or as many threads as `jobs` in `ohmic::RunOptions` says. The first axis varies fastest. `sweep_points` takes a list of points instead, such as random ones. Values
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

## Versions

The interface may change with every version until 1.0. `ohmic_abi_version()` has a number that changes when a compiled program cannot use the library any more. Compare it with
`OHMIC_ABI_VERSION` of the header; `ohmic.hpp` does that when it loads a circuit. Structs with options begin with their size: set `size` to `sizeof` of the struct and everything else that
you do not need to 0.

## Limits and safety

The limits are those of the command line. They catch mistakes and do not protect against strangers:

- A netlist has at most 5,000,000 statements, 5,000,000 elements, 2,000,000 instances of subcircuits and 100,000 includes. A file has at most 256 MiB, and a sweep at most
  1,000,000 points.
- Neither the time nor the memory of a simulation is limited. If the memory runs out, the program ends.
- A netlist can read any file that your program may read, with `.include`, `.lib` and `.hdl`. This is the default of all interfaces, and cannot be changed here. It cannot write files or start
  programs.
- `.control` scripts are not run.

So do not load netlists of strangers in this way. The [HTTP server](../guide/server.md#what-a-netlist-may-do) is made for them.

A library that you pass on contains models from others, whose [notices](https://github.com/CyberdyneCorp/ohmic/blob/main/crates/ohmic-capi/THIRD-PARTY.md) have to stay with every copy.

## What is missing

- Specifications with limits (`verify`, `optimize`, `rank`, `faults`), value change dumps and the vectors of Verilog modules, which the Python package has.
- Rows while they are computed, results that do not fit into memory, files with results, and the GPU. The [program](../guide/command-line.md) has them.
- Compiled packages, a test on Windows, and one of the static library on macOS.
- A library in place of `libngspice`. The functions here have other names and another order of calls, so KiCad and other programs made for ngspice cannot use it.
