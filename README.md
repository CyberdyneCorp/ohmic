# Ohmic

Ohmic is a circuit simulator written in Rust. It reads SPICE netlists, runs from the command line,
has a terminal interface built on [Termite](https://github.com/vanedaltro/termite), where you write a
netlist and see its waveforms and values beside it, and can serve simulations over HTTP.

The project is young. Today it covers everyday SPICE: `.op`, `.dc`, `.tran`, `.ac`, `.noise`, `.tf`,
`.sens`, `.pz`, `.disto` and S-parameters, with subcircuits, parameters, measurements, `.control`
scripts, digital parts, and models of diodes, BJTs, JFETs, power MOSFETs and MOSFETs: level 1,
[BSIM3 and BSIM4](docs/guide/netlist.md#bsim3-and-bsim4), the latter two also in bins. The
[roadmap](docs/plan.md) shows what comes next.

```sh
cargo install --path crates/ohmic-cli
ohmic run examples/rc_step.cir
ohmic run examples/bsim4_inverter.cir
ohmic tui                                # write a circuit, F5 simulates it
ohmic tui examples/rectifier.cir
ohmic sweep examples/monte_carlo_filter.cir --monte-carlo 500 --vary r=gauss:1%
ohmic serve
```

| Read | For |
| --- | --- |
| [User guide](docs/guide/README.md) | Netlists, analyses, command line, terminal interface |
| [Simulation server](docs/guide/server.md) | Running simulations from other programs |
| [Differences from ngspice](docs/guide/differences-from-ngspice.md) | What to expect when moving a deck |
| [Plan and roadmap](docs/plan.md) | Architecture and milestones |
| [Performance](docs/performance.md) | Speed and accuracy beside ngspice and RustSpice |
| [GPU](docs/gpu.md) | State of the WebGPU backend |

Run `just` to list the development tasks, and `just ci` before sending a change.

Licensed under MIT or Apache-2.0, at your option. The crate `ohmic-bsim`, for the BSIM3 and BSIM4
transistor models, also falls under the terms of the University of California, Berkeley, whose BSIM
Research Group developed these models: see [its notice](crates/ohmic-bsim/NOTICE.md).
