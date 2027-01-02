# Ohmic

Ohmic is a circuit simulator written in Rust. It reads SPICE netlists, runs from the command line,
has a terminal interface built on [Termite](https://github.com/vanedaltro/termite), where you write a
netlist and see its waveforms and values beside it, and can serve simulations over HTTP.

**[Try it in your browser](https://cyberdynecorp.github.io/ohmic/)**: draw a circuit or write a netlist, and see its
waveforms and spectrum. The page has the simulator inside, compiled to WebAssembly.

The project is young. Today it covers everyday SPICE: `.op`, `.dc`, `.tran`, `.ac`, `.noise`, `.tf`,
`.sens`, `.pz`, `.disto`, loop gain (`.stb`), S-parameters and periodic steady states with their noise and small signals (`.pss`, `.hb`, `.pnoise`, `.pac`), modulated signals (`.env`) and load-pull, with subcircuits, parameters, measurements, `.control`
scripts, digital parts, and models of diodes, BJTs (Gummel-Poon, VBIC and HICUM Level 2), JFETs, MESFETs, HFETs, IGBTs, power MOSFETs and
MOSFETs: levels 1 to 3, 6 and 9,
BSIM1, BSIM2, [BSIM3 and BSIM4](docs/guide/netlist.md#bsim3-and-bsim4), [HiSIM2](docs/guide/netlist.md#hisim2), [HiSIM_HV](docs/guide/netlist.md#hisim_hv) and
[BSIMSOI](docs/guide/netlist.md#transistors-on-an-insulator), the latter five also in bins, as the open PDKs
[SKY130 and GF180MCU](docs/guide/pdk.md) have them. Models in [Verilog-A](docs/guide/verilog-a.md), such as PSP103 of IHP SG13G2
and the [open models](docs/guide/verilog-a.md#checked-models) BSIM-BULK, BSIM-CMG, BSIM-SOI 4.7 and MEXTRAM,
are compiled from their source text. Digital modules in [Verilog](docs/guide/verilog.md) and [SystemVerilog](docs/guide/systemverilog.md) run beside the analog circuit, and
[modules in Verilog-AMS](docs/guide/verilog-ams.md) have analog and digital parts. Schematics of [KiCad](docs/guide/schematics.md#kicad) run without an export, and netlists that
[Xschem](docs/guide/schematics.md) writes run as they are.

For boards there are the pins of [IBIS files](docs/guide/ibis.md), [specifications](docs/guide/specifications.md) that check limits over corners and tolerances,
an [optimiser](docs/guide/optimization.md) that finds values of parts, [what matters most and what a failed part does](docs/guide/what-if.md), and [losses with safe operating areas](docs/guide/losses.md). For chips there are
[wires extracted from a layout](docs/guide/layout.md), [logic cells](docs/guide/characterization.md) characterised for OpenROAD, and a
[comparison of a layout with its schematic](docs/guide/lvs.md) (LVS) for SKY130, GF180MCU and IHP SG13G2. The
[roadmap](docs/plan.md) shows what comes next.

With [Rust](https://www.rust-lang.org/tools/install) 1.88 or later this installs the program `ohmic`:

```sh
cargo install --locked ohmic
```

In a copy of the repository, `cargo install --locked --path crates/ohmic-cli` installs the version there. It also has the examples:

```sh
ohmic run examples/rc_step.cir
ohmic run examples/bsim4_inverter.cir
ohmic tui                                # write a circuit, F5 simulates it
ohmic tui examples/rectifier.cir
ohmic sweep examples/monte_carlo_filter.cir --monte-carlo 500 --vary r=gauss:1%
ohmic verify examples/specifications/amplifier_corners.spec
ohmic optimize examples/optimization/sallen_key.spec
ohmic rank examples/what_if/regulator.spec
ohmic faults examples/what_if/regulator.spec
ohmic lvs examples/lvs/inverter.gds examples/lvs/inverter.spice --process sky130
ohmic serve
```

| Read | For |
| --- | --- |
| [Documentation as a web page](https://cyberdynecorp.github.io/ohmic/docs/) | Everything below, with circuits that run and a search |
| [Tutorial](docs/tutorial/README.md) | Five courses: circuits with SPICE from the beginning, the SPICE language, Verilog-A with Verilog-AMS, [a board](docs/tutorial/boards/drawing.md) and [a chip](docs/tutorial/chips/open-pdk.md) |
| [Library](docs/library/README.md) | Simulating from your own program |
| [Python](docs/library/python.md) | Netlists in, NumPy arrays out. The package is built from source, and not on PyPI |
| [C and C++](docs/library/c.md) | A library with headers for C99 and C++20, built from source |
| [Go](docs/library/go.md) | A package with slices and contexts, on top of the library for C |
| [User guide](docs/guide/README.md) | Netlists, analyses, command line, terminal interface |
| [Simulation server](docs/guide/server.md) | Running simulations from other programs |
| [Differences from ngspice](docs/guide/differences-from-ngspice.md) | What to expect when moving a deck |
| [Simulator in the browser](docs/guide/browser.md) | Schematic editor, oscilloscope, links |
| [Changes](CHANGELOG.md) | What each version brings, and its known limits |
| [Plan and roadmap](docs/plan.md) | Architecture and milestones |
| [Performance](docs/performance.md) | Speed and accuracy beside ngspice and RustSpice |
| [GPU](docs/gpu.md) | State of the WebGPU backend |
| [Web page](web/README.md) | How the page is built and tested |

Run `just` to list the development tasks, and `just ci` before sending a change.

The web page needs Node 22.12 or later. `just web-setup` installs the rest:

```sh
just web-setup
just web-build                           # makes web/dist
just web-preview                         # serves it at http://localhost:4173/ohmic/
just web-ci                              # all checks of the page
```

The Python package has a workspace of its own in `python`. `just python-ci` builds and tests it, with Python 3.11 or later.
`just capi` builds the library for C and C++, and `just capi-test` tests it with the compilers of the system. `just go-ci` tests the Go package in the folder `go`, with Go 1.24 or later.

Licensed under MIT or Apache-2.0, at your option. The crate `ohmic-bsim`, for the BSIM transistor
models, also falls under the terms of the University of California, Berkeley, whose BSIM Research
Group developed these models: see [its notice](crates/ohmic-bsim/NOTICE.md). The crate `ohmic-hicum`
has the HICUM Level 2 bipolar transistor model, developed by Michael Schroter and his team: see
[its notice](crates/ohmic-hicum/NOTICE.md). The crate `ohmic-hisim` has the MOSFET models HiSIM2
and HiSIM_HV, developed by Hiroshima University and STARC: see [its notice](crates/ohmic-hisim/NOTICE.md).
