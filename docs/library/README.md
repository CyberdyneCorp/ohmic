# Ohmic as a library

Ohmic is made of Rust crates, and its command line program is only one user of them. Your own program can load a netlist, run
it and read the results as numbers.

A **netlist** is the text that describes a circuit. If you have never written one, start with the
[tutorial](../tutorial/README.md).

## Add it to a project

The crates are on [crates.io](https://crates.io/crates/ohmic-session):

```toml
[dependencies]
ohmic-base = "0.5"
ohmic-session = "0.5"
ohmic-results = "0.5"
```

They need Rust 1.88 or later, and neither a C compiler nor other libraries. The interface is young and may change
from one version to the next, as from 0.4 to 0.5. Use the same version of every crate: they are published together. For changes that no version has yet, name the repository with
`git = "https://github.com/CyberdyneCorp/ohmic"` and a commit with `rev = "..."`, the same one for each crate.

Simulations are many times slower in a debug build. Use `cargo run --release` for anything but small circuits.

## Which crate to use

| You want to | Crate |
| --- | --- |
| Load, run and sweep netlists | `ohmic-session`. Start here |
| Stop a simulation, handle errors and messages | `ohmic-base` |
| Read waveforms by name, write and read files | `ohmic-results` |
| Write a [device model](devices.md) | `ohmic-device`, and `ohmic-models` for its tools |
| Run `.control` [scripts](../guide/scripts.md) | `ohmic-control` |
| [Characterize logic cells](../guide/characterization.md), read, write and compare Liberty files | `ohmic-liberty` |
| Put the [HTTP server](../guide/server.md) into your program | `ohmic-server` |
| Use Ohmic from a program in [C or C++](c.md) | `ohmic-capi`, which has no interface for Rust |
| Use Ohmic from a program in [Go](go.md) | `ohmic-capi` as well, below the Go package in the folder `go` |
| Write the JSON documents of the program, or compare a layout in its steps | `ohmic-report` |
| Compile [Verilog-A](../guide/verilog-a.md) without a netlist | `ohmic-veriloga` |
| Compile and run [digital Verilog](../guide/verilog.md) without a netlist | `ohmic-verilog` |

The other crates do the work behind these: `ohmic-syntax` reads text, `ohmic-circuit` makes a circuit of it, `ohmic-engine` and
`ohmic-rf` solve it, and `ohmic-measure` takes the measurements. You rarely name them yourself.

## A first program

This divider has 9 V at its top, and a third of it at the output:

```rust
use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "A voltage divider
V1 in  0   9
R1 in  out 2k
R2 out 0   1k
.op
.meas op third find v(out)
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Messages use the path, and files that the netlist includes are looked for beside it.
    let (session, loaded) = Session::parse("divider.cir".into(), NETLIST.to_owned(), &[]);
    let Some(session) = session else {
        return Err(format!("{:?}", loaded.diagnostics).into());
    };

    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let output = &points[0].analyses[0].measurements[0];

    assert_eq!(output.name, "third");
    assert!((output.value.clone()? - 3.0).abs() < 1e-6);
    Ok(())
}
```

- `Session::parse` reads the text. If it has errors there is no session, and `loaded.diagnostics` says what is wrong and
  where.
- `run_all` performs every analysis of the netlist. Its answer has one entry for each point of a `.step` sweep, or a
  single one without a sweep.
- `CancelToken` can stop a simulation from another thread.

Every program on these pages is complete. The tests of Ohmic compile and run each one, so the numbers after `assert` are
results of this version.

## Pages

1. [Loading netlists](loading.md): from text, files or memory, with parameters, limits and messages
2. [Running and reading results](running.md): waveforms, measurements, warnings, errors, progress, stopping, and running step by step beside another program
3. [Sweeps](sweeps.md): many variants of a circuit, on several cores
4. [Result files](files.md): CSV, raw files, value change dumps and Touchstone
5. [Your own device model](devices.md): equations of a new part, written in Rust
6. [Python](python.md): a package with results as NumPy arrays
7. [C and C++](c.md): a library with headers for C99 and C++20
8. [Go](go.md): a package with slices, contexts and rows during a run
9. [Other languages](other-languages.md): the command line and the HTTP server
10. [Your own web page](web-pages.md): the WebAssembly module
11. [API](https://cyberdynecorp.github.io/ohmic/docs/library/api/): every public type and function of the crates

## What is missing

- The [package for Python](python.md), the [library for C and C++](c.md) and the [package for Go](go.md) have to be built from source. [Other languages](other-languages.md) start the program,
  use the server, or call the functions of C.
- There is no builder for circuits. A program that makes circuits writes netlist text, as with `format!`.
- One simulation in the time domain runs on one thread, except for parts of `.pss` and `.hb`, and circuits in which at least 200 transistors of BSIM or HiSIM are
  at work. Several cores help most with [sweeps](sweeps.md).
