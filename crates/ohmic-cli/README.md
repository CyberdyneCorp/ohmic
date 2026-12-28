# ohmic

Ohmic is a circuit simulator in pure Rust. It reads SPICE netlists with subcircuits, measurements and `.control` scripts, has the BSIM, HICUM and
VBIC transistor models, compiles Verilog-A from its source, and runs digital Verilog beside the analog circuit.

This package is the program. Rust 1.88 or later builds it, without a C compiler.

```sh
cargo install --locked ohmic
ohmic run circuit.cir     # simulates a netlist
ohmic tui                 # write a circuit and see its waveforms
ohmic serve               # simulations over HTTP
```

The [documentation](https://cyberdynecorp.github.io/ohmic/docs/) has a tutorial, a guide and the
[differences from ngspice](https://cyberdynecorp.github.io/ohmic/docs/guide/differences-from-ngspice/).

To simulate from your own program, take [`ohmic-session`](https://crates.io/crates/ohmic-session). There is also a
[simulator in the browser](https://cyberdynecorp.github.io/ohmic/).

Ohmic is young: check results that matter with a second simulator.

Licensed under MIT or Apache-2.0, at your option.
