# Plan and roadmap

Ohmic (working name) is a circuit simulator written in Rust, with a command line and a graphical
terminal interface built on Termite. The goal is to do what RustSpice and ngspice do, with code
that is easier to trust and change. The [source audits](research/README.md) hold the evidence.

## Size of the goal

| | RustSpice | ngspice | Consequence |
| --- | --- | --- | --- |
| Dot-commands | subset; refuses `.tf .sens .pz .disto` | 66 | Order by how often real decks need them |
| Script commands | only `pre_osdi` | 150 (79 core) | Own milestone |
| Device models | MOS1 near complete, others partial | 57 directories, about 463,000 lines | Native core set; the rest in Verilog-A |
| Mixed-signal | none | 81 XSPICE code models | Own milestone |
| RF | HB, PSS, S-parameters, load-pull | the same and more | After AC and transient are stable |
| GPU | batched DC only (Metal, CUDA) | none | One WebGPU backend |

Everyday SPICE is modest. Full ngspice parity is a long programme, and compatibility with vendor
dialects is open ended. Each milestone below is useful on its own.

## Better than RustSpice: measurable rules

| RustSpice today | Our rule | Enforced by |
| --- | --- | --- |
| Functions up to 1,963 lines | 80 lines, with a written reason for numeric kernels | clippy |
| 6,732-line parser that prints numbers back to text | Text is parsed once into a typed tree | review |
| 148 of 241 `unsafe` blocks unexplained | `unsafe` denied, except in `ohmic-capi`, where each use has its reason beside it, and in one call of the GPU probe | lints |
| About 150-field global device struct | One device trait, one batch per model | architecture |
| Requested analysis or parameter sometimes dropped silently | Unsupported input is an error or a warning, never silent | tests |
| "GPU" backends that run on the CPU | A backend reports missing hardware as an error | tests |
| Benchmark harness is 91 % of the CLI crate | Tools live outside shipped crates | layout |
| Skipped checks count as passed | A missing tool is reported as a skip | tests |

## Architecture

Dependencies point down only.

| Layer | Crate | Owns |
| --- | --- | --- |
| 0 | `ohmic-base` | Identifiers, diagnostics, numbers, cancellation |
| 0 | `ohmic-linalg` | Sparse LU, real and complex |
| 1 | `ohmic-syntax` | Lexer, spanned tree, includes, expressions with derivatives |
| 1 | `ohmic-results` | Tables, streaming sinks, raw files, CSV, decimation |
| 1 | `ohmic-device` | The device trait, stamps, parameter descriptors, conformance tests |
| 1 | `ohmic-parasitics` | Resistors and capacitors of a layout from DSPF and SPEF, and their reduction |
| 1 | `ohmic-extract` | Devices and wires in a layout in GDSII or OASIS: [design](../crates/ohmic-extract/DESIGN.md) |
| 1 | `ohmic-kicad` | Schematics of KiCad, turned into netlists: [design](../crates/ohmic-kicad/DESIGN.md) |
| 1 | `ohmic-gpu` | Batches of small circuits whose linear systems a GPU solves |
| 2 | `ohmic-models` | Built-in devices |
| 2 | `ohmic-engine` | Newton, integration, analyses |
| 2 | `ohmic-measure` | `.meas`, Fourier, vector maths |
| 3 | `ohmic-bsim` | BSIM1 to BSIM4 and BSIMSOI, on the parts that `ohmic_models::kit` shares |
| 3 | `ohmic-tcad` | Devices simulated from their doping, as in CIDER: [design](../crates/ohmic-tcad/DESIGN.md). Diodes and bipolar transistors in one and two dimensions, and MOSFETs |
| 3 | `ohmic-ibis` | IBIS files of digital chips, and the buffers behind their pins: [design](../crates/ohmic-ibis/DESIGN.md) |
| 3 | `ohmic-rf` | Periodic steady state by shooting and by harmonic balance |
| 3 | `ohmic-veriloga` | Verilog-A models from source text, compiled to programs over batches of devices |
| 3 | `ohmic-hisim` | HiSIM2 and HiSIM_HV, on the parts that `ohmic_models::kit` shares |
| 4 | `ohmic-hicum` | HICUM Level 2: the Verilog-A file of the model, compiled when a circuit needs it |
| 4 | `ohmic-verilog` | Digital Verilog, and modules with analog and digital parts, from source text; run by a machine that `ohmic-event` keeps in step |
| 5 | `ohmic-event` | Digital parts, bridges, code models of XSPICE, and the past of transmission lines |
| 6 | `ohmic-circuit` | Parameters, subcircuits, model lookup, compiled circuit |
| 7 | `ohmic-lvs` | Comparison of the netlists of a layout and its schematic: [design](../crates/ohmic-lvs/DESIGN.md) |
| 7 | `ohmic-session` | Load, run, sweep, alter: the public library API |
| 8 | `ohmic-liberty` | Characterises logic cells, reads, writes and compares Liberty files: [design](../crates/ohmic-liberty/DESIGN.md) |
| 8 | `ohmic-control` | `.control` scripts |
| 8 | `ohmic-server` | The HTTP server |
| 8 | `ohmic-report` | What the command line and the interface for C share: documents in JSON, and the way from a layout and a schematic to their comparison |
| 8 | `ohmic-wasm` | The simulator as a WebAssembly library, for the page in `web` |
| 8 | `ohmic-python` | The Python package, in the folder `python` with a workspace of its own |
| 9 | `ohmic-tui` | The terminal interface |
| 9 | `ohmic-capi` | The interface for C and C++, the only crate with `unsafe` code: [design](../crates/ohmic-capi/DESIGN.md) |
| 10 | `ohmic-cli` | The command line |

**Device contract.** A device returns its static current `f`, its charge `q`, and their
derivatives `G` and `C`. The engine alone integrates. One evaluation then serves operating point,
DC, transient, AC, noise, pole-zero and harmonic balance. Models in Verilog-A use the same form.

**Verilog-A.** `ohmic-veriloga` is a compiler of our own for the compact-model part of the Verilog-AMS standard 2.4,
in safe Rust, so that it also works in the browser. Models come from their source text with `.hdl "file.va"`. Compiled `.osdi` files are never loaded, as they are machine
code from others: [their sources](guide/verilog-a.md#compiled-models) take their place. BSIM4, PSP103 with its variants, JUNCAP200, MOSVAR, R3, VBIC 1.3, EKV 2.6 and the open models of the Compact Model
Coalition [agree with ngspice](guide/verilog-a.md#checked-models). Modules can
[lie inside others](guide/verilog-a.md#modules-inside-modules); the hierarchy is written out as one module. For each set of parameters that decides the structure of a device, the compiler makes one program over
batches of devices. It is plain data, so that machine code or a shader could be made of it later. The
[design](../crates/ohmic-veriloga/DESIGN.md) describes all stages.

**Python.** The [package](library/python.md) is a thin layer over `ohmic-session`, made with PyO3 and maturin. It has its own workspace and lock
file, so that nothing else needs Python, and PyO3 and rust-numpy are its only direct dependencies from outside. Our code there has no
`unsafe` either; the macros of PyO3 generate some. A calculation has a thread of its own, while the thread of the caller looks for Ctrl+C and
reports progress. It is not on PyPI.

**C and C++.** [`ohmic-capi`](library/c.md) offers programs in C and C++ most of what the Python package has, as a shared or static library with headers written by hand. It also passes rows on while a
run computes them, and compares layouts with schematics. A program
gets numbers in place of pointers to objects, so that a wrong or freed one is an error and not a crash. It is no replacement for the shared library of ngspice, whose functions have other
names. It has been tried on Linux with GCC, and the shared library on macOS by the automatic tests: not on Windows, and not with miri or valgrind.
A script makes an [xcframework](library/c.md#on-macos-ios-and-ipados) of the static library for macOS, iOS and iPadOS, which the automatic tests use in the simulator of iOS. The library [never ends the process, and makes and loads no machine code](library/c.md#in-a-program-that-owns-the-process), which iOS asks for.
A part that would, such as the GPU or a compiler to machine code, has to stay out of it.

**Go.** The [package](library/go.md) in the folder `go` is a module of its own on top of `ohmic-capi`, with cgo and without other dependencies. Signals are copies, so that no slice can point to memory that was freed. What the user forgets to close, the runtime
closes. The library runs functions for progress and rows in the thread that called it; the package hands their news to the goroutine of the user, so that a panic there never crosses a frame of Rust. The static library is the default.

**Warnings about results.** What the user should know about a result that is there, such as a part of the circuit
without a path to ground or a junction after thermal runaway, is a `SimWarning`. An analysis gives it to `Observer::warning`, once however many points share
it, and sessions list it with the outcome of the analysis. Every front end shows it once per run. A new kind of warning
is a new variant; it holds names and no numbers, which would differ from point to point.

**Linear solver.** A KLU-style solver of our own, written from the published algorithms. Newton
solves one pattern thousands of times, so reusing the pivot order matters most. In a rough probe
on synthetic matrices this was 3 to 300 times faster than `faer` on circuit-like patterns, while
`faer` won one large mesh. `faer` may be added for that case. The order of elimination counts on diagonal pivots. Where the
values forbid them, as in a mesh of inductors at rest, the factors fill in; at twice the predicted entries the solver also
tries an order of the columns that suits any pivots, and takes it only if it has fewer entries ([numbers](performance.md#meshes-of-inductors)). A matrix that the solver calls singular although every
node has a path to ground is added up and factored again with numbers of twice the digits, and so is the residual. The
same happens if a trial shows that rounding decides a voltage: once per operating point, every 16 matrices of a
transient, and whenever the frequency has doubled. An answer that changes with the last digit of the device values is
refused even then. Meanwhile no transistor rests: the residual with more digits and the test for convergence have to see the same currents.

**"Fully in Rust".** No C, C++ or Fortran is compiled or linked by our build. Only tests compile programs in C and C++, to try the headers. Models in Verilog-A become
programs that Ohmic interprets, never machine code from outside.

**Terminal interface.** Layout, tables, editor, palette and themes come from Termite. Its chart
redraws every sample and is not a waveform viewer, so we build `WaveView` on Termite's custom widget
contract with our own decimation: 100,000 samples took about 2 ms a frame at best, against
18 ms for the built-in chart. The simulator runs on a worker thread and never waits for the screen.

## Multi-core and GPU

| Work | Where | Why |
| --- | --- | --- |
| Sweeps, corners, Monte Carlo | One circuit per CPU core | Independent; scales best |
| Device evaluation in one large circuit | CPU threads above a measured size | Serial stamping keeps results identical at any thread count |
| Independent blocks in the sparse LU | CPU threads, later | Needs large circuits to pay off |
| Tens of thousands of small, same-shape circuits | GPU | RustSpice measured 1.6 to 2.3 times a 12-core CPU here |
| One circuit | CPU | Sparse LU has little parallelism, and GPUs lost on larger circuits |

One backend, `ohmic-gpu`, uses `wgpu`: Vulkan on NVIDIA and AMD, Metal on Macs. Facts checked in
`wgpu` 31.0.1:

- 64-bit floats exist only on Vulkan. Metal has none.
- On Macs we use pairs of 32-bit floats. These need strict arithmetic.
- Plain WGSL does not promise that anywhere. On two software Vulkan drivers it broke the pairs,
  and on Metal `wgpu` leaves fast-math on.
- Our shaders therefore guard every rounded result with a value the compiler cannot predict. This
  is exact on both software drivers, on an NVIDIA and on an Intel GPU. **It still has to be proved on
  AMD and Apple GPUs**, with the probe described in [gpu.md](gpu.md).

Rules for the GPU path:

1. The CPU checks every GPU answer against the 64-bit residual, and solves again any point that fails.
2. `--device auto` uses the GPU only where a benchmark shows a gain. `--device gpu` fails if there is none.
3. Reports name the device that did the work.

## Roadmap

| Milestone | Contents | Done when |
| --- | --- | --- |
| **M0 Foundation** | Crates, frozen interfaces, `justfile`, CI, one slice from text to raw file | R, C, diode and sources run `.op`, `.dc`, `.tran`, `.ac` |
| **M1 Everyday SPICE** | Subcircuits, parameters, includes, R C L K V I E F G H B D Q J M(1) S W, `.noise`, `.meas`, raw and CSV files, CLI, TUI, multi-core sweeps | Reference decks match ngspice within stated tolerance |
| **M2 GPU sweeps** | Strict-arithmetic proof on Metal, Vulkan and Metal batches of operating points, cost model | Same answers as the CPU on an NVIDIA, an AMD and an Apple GPU |
| **M3 Foundry models** | Verilog-A, BSIM3 and BSIM4, HSPICE dialect, binning | Open PDK inverter and ring oscillator match ngspice |
| **M4 RustSpice parity** | S-parameters, Touchstone, HB, PSS, load-pull, adjoints, Python | Every working RustSpice feature has a passing deck |
| **M5 Scripts** | `.control`, 79 core commands, vector functions, `.tf .sens .pz .disto`, PSpice and LTspice dialects | ngspice regression decks run |
| **M6 Mixed-signal** | Event engine, digital and analog code models | XSPICE example decks match |
| **M7 Full ngspice list** | C API, periodic noise and quasi-periodic RF, remaining models, CIDER | Parity table has no open row |
| **M8 Verilog-AMS** | Digital Verilog, modules with analog and digital parts, connect modules, `wreal` | An 8-bit SAR converter of Verilog logic, a Verilog-A comparator and a SPICE capacitor array gives the right codes, also in the browser |
| **M9 Boards** | Schematics of KiCad, IBIS files of the pins of digital chips | A schematic drawn in KiCad runs without a change by hand, and an IBIS driver on a line gives the waveforms that its file contains |
| **M10 RF** | Small signals around a periodic state, load-pull with two tones, lines in every periodic analysis, modulated signals | A power amplifier with a modulated signal and a mixer over its band give the results of a long transient analysis |
| **M11 Specifications** | A file with limits for measurements, checked over corners, temperatures and random variations, with the yield | One command says for a design whether it passes, and where it fails; its exit code serves a CI |
| **M12 Layout and cells** | Netlists with parasitics, large circuits, characterising logic cells | An open PDK block extracted from its layout runs as fast as in ngspice, and a Liberty file made by Ohmic works in OpenROAD |
| **M13 Layout against schematic (LVS)**, nice to have, last | Compare two netlists, find the devices in a layout | The same verdicts as Netgen, Magic and KLayout on blocks of the open PDKs, with and without mistakes put in on purpose |

M0 and M1 are done. M13 [compares layouts with schematics](guide/lvs.md), and is done but for the devices that it refuses. The terminal interface also edits netlists beside their results and runs their scripts. M11 is done but for the points under [what is missing](guide/specifications.md#what-is-missing). Of the later milestones, these parts exist: the shaders and probe of M2 and
batches of operating points whose linear systems a GPU solves, with `--device gpu`, the Verilog-A compiler, BSIM3, BSIM4 and binning of M3,
S-parameters, Touchstone files, PSS, HB, load-pull and the Python package of M4, with contours on a Smith chart in the browser, and the periodic noise and the [interface for C](library/c.md) of M7, the noise also with two tones ([design](../crates/ohmic-rf/DESIGN.md)), scripts and `.tf .sens .pz .disto` of M5, and the event engine with
79 of the 81 code models of M6. The other two, `d_process` and `d_cosim`, start other programs or load machine code; they stay
errors that say so.
Of the remaining devices of M7, MOS levels 2, 3, 6 and 9, the MESFET `Z` of Statz, the bipolar transistor VBIC, the JFET of
Parker and Skellern, the IGBT and the GaAs transistor of PSpice and the transmission lines `T`, `O`, `Y`, `P` and `U` are done, and so are the MESFETs and
HFETs of Shur (levels 2 to 6 of `Z`), BSIM1, BSIM2, BSIM3 from 3.0 on, BSIMSOI 4.4 with BSIM3SOI PD, DD and FD, HiSIM2 2.8.0, HiSIM_HV 2.2.0, and HICUM Level 2. BSIM-BULK, BSIM-CMG, BSIM-IMG, BSIM-SOI, PSP104, L-UTSOI, HICUM/L2, MEXTRAM, ASM-HEMT and MVSG-RF run from their
published Verilog-A source ([what was checked](guide/verilog-a.md#open-models-of-the-compact-model-coalition)). Open are
MVSG_CMC, whose source needs a registration, and [HiSIM_HV 1.2.4](#decisions-for-the-owner).

**Verilog-AMS (M8, done but for what each step names).** Digital logic, analog equations and SPICE elements in one simulation, read from `.v`, `.sv`, `.va` and `.vams` files.
It builds on the Verilog-A compiler of M3, for the syntax and the analog blocks, and on `ohmic-event`, for the time queue and the
meeting of events and time steps. The steps, each useful on its own:

1. Digital Verilog: four-state values, vectors, `assign`, `always`, `initial`, delays, non-blocking assignments and hierarchy, as a
   part of a SPICE netlist. Reference: the output of Icarus Verilog. Done: `.hdl "file.v"` and an `N` element, with functions, tasks,
   generated parts, memories, `fork`, `force`, names in other scopes, user-defined primitives, switches, strengths as ranges, files and delays of paths
   ([guide](guide/verilog.md), [design](../crates/ohmic-verilog/DESIGN.md)). Open, each an error that names it: `config` and libraries, `$fread`, `%u` and `%z`,
   the modes `a` and `r+` of `$fopen`, files to read whose name is not constant, the decay of charges, delays of `tranif0` and its relatives, delays of nets that such a switch or an
   `inout` pin touches, a part of a signal as a port, braces at an `inout` port, `force` for an input of a module, arrays of events, `tran` between two analog nodes, and names in other modules
   in the first value of a variable. A circuit with many digital nodes is slower than in ngspice, as each of them is an unknown of the matrix. Checks of times in `specify` do nothing, with a warning.
   The design language of SystemVerilog, IEEE 1800-2017, is done too, for files that end in `.sv`: types, packages, interfaces, the three kinds of `always`,
   `unique` and `priority`, and the statements of loops ([guide](guide/systemverilog.md), [design](../crates/ohmic-verilog/DESIGN.md#systemverilog)). References: Icarus Verilog 12 and Verilator 5.020.
   Open in it, each an error that names it: `chandle`, `shortreal`, tagged unions, `let`, `bind`, `alias`, `export`, `checker`, functions of other languages,
   texts from arguments of macros (`` `" ``), `++` and assignments inside expressions, a `typedef` before its type, `$` in sets, real members of structures,
   patterns for unions and as targets, virtual interfaces, expressions in a `modport`, arrays of interfaces as one port, interfaces as ports that the netlist connects,
   unpacked arrays as ports of arrays of instances, modules inside modules, unpacked arrays as parameters that an instance can set, `ref` for an element whose number is not constant,
   slices of unpacked arrays at places that are not constant, unpacked arrays in a stream that is assigned to, arguments of routines in a `modport`, and
   functions with `output`, `inout` or `ref` arguments inside expressions.
   Its language for test benches is done but for classes: immediate and concurrent assertions, `string`, queues, dynamic and associative arrays, `join_any`, `join_none`,
   `mailbox`, `semaphore`, `process`, `clocking` and `program` ([guide](guide/systemverilog.md#test-benches)). `examples/converter_bench.cir` checks an analog voltage with it.
   Open, each an error that names it: `covergroup`, `->>`, tasks that call themselves, functions that do so and give something back by their arguments,
   `ref` for an element whose number is not constant, and in assertions `intersect`, `within`, `first_match`, `until`, `strong` and `s_eventually`, variables in
   sequences, several clocks, and assertions inside procedures. [Classes and random values](#classes-and-random-values-in-systemverilog) need a decision.
2. Events and waveforms in analog blocks: `cross`, `above`, `timer`, `transition`, `slew`, `absdelay` and `last_crossing`. Done
   ([guide](guide/verilog-a.md#events-and-waveforms), [design](../crates/ohmic-veriloga/DESIGN.md#memory-and-events)). Open:
   `final_step`, `ac_stim`, the `zi_` filters, and models that keep values in `.pss`, `.hb`, `.pnoise` and `.sens`.
3. Modules with analog and digital parts, disciplines, and connect modules that are inserted where the two meet. Done
   ([guide](guide/verilog-ams.md), [design](../crates/ohmic-verilog/MIXED.md)). With `examples/mixed_converter.cir` the goal of the
   milestone is reached: all 256 codes are right, natively and with the WebAssembly file under Node.js; the example also runs in the browser. Six lessons of the
   [tutorial](tutorial/README.md#analog-and-digital-together) teach it, and two more
   build a timer 555 and an op-amp 741 with a test bench that checks itself. A third one measures a converter with random errors, a fourth one builds a PLL,
   a fifth one a buck converter with a digital controller, and the front page has all five with knobs. Digital code reads voltages inside other modules. A
   possible speed-up: after each digital event the solver takes a few short steps, also if nothing changed for the analog half, as at most edges of a clock. The time step follows oscillators, so that `cross` loses no period
   ([design](../crates/ohmic-veriloga/DESIGN.md#memory-and-events)); a wave from another element still needs `$bound_step`. Open: `$rdist_normal` and its relatives in digital code, access to drivers, `paramset`, and names in other modules from analog code.
4. Real numbers on nets. Done: `wreal`, `nettype real name`, `absdelta`, and bridges to analog nodes in both directions
   ([guide](guide/verilog-ams.md#nets-with-real-numbers), [design](../crates/ohmic-verilog/MIXED.md#nets-with-real-numbers)). Missing: a `nettype` with a
   resolution function. It takes a dynamic array of drivers, so it needs those arrays and `foreach` first, and the public documents do not say when such a function
   runs. Icarus Verilog, the reference, has none. For the same reason two numbers at a time on one net are an error.
5. VCD files, and buses in the scope and the terminal interface. Done: `$dumpvars` and its companions, `ohmic run -o x.vcd`, `eprvcd`,
   the server, Python and the page write dumps ([guide](guide/command-line.md#value-change-dumps)). `d_source` reads them as a stimulus, as it reads its tables.
   Reference: the dumps of Icarus Verilog, with the same changes of every signal. Buses are the vectors of modules, or bits that the
   user names. Missing: buses of signals inside a module that are at no pin (they are in the file of `$dumpvars`), and dumps
   of several points of a sweep.

**Beside another program.** Done: a transient analysis goes on until a time that the program gives, sources written with `external` follow what it says
about the next slice, and it reads voltages in between, in [Rust](library/running.md#step-by-step-beside-another-program) and
[Python](library/python.md#step-by-step-beside-your-program). The end of a slice counts as a corner only if the program has changed something there. Missing:

- **The WebAssembly file.** A program in Rust that is compiled for the browser can do all of this, but `ohmic_wasm` offers only `simulate`, which returns at the end. It needs
  a class beside it that holds a `Session` and a `PausedTransient`, applies the limits of the page to each slice, and hands out rows in the events that exist.
- **Going back in time**, for a program that finds out within a slice that something happened earlier. Until then slices have to be short.
- **Digital inputs.** A pin is a voltage, which reaches a module through a bridge. A digital node that the program sets would save the bridge.

The source is the Verilog-AMS Language Reference Manual 2.4 of Accellera with the Verilog standard it extends. Other simulators
serve for comparison only. The sources of RSpice, which has such a compiler, are not read or copied: its license reserves modified copies.

**Transmission lines.** A line is two linear equations between its voltages and currents. At rest and for small signals their
factors follow from the telegraph equations at one frequency, through `DeviceModel::dispersion`. In a transient,
`ohmic-event` keeps the waveforms and sets the factors as drives, like the output of a digital bridge: the device
still does not integrate, and the engine knows nothing about lines. The model comes from the tables of Laplace transforms
for the telegraph equations and from recursive convolution with joined pieces of the past, not from the source of ngspice.
Coupled lines use the same parts, with one mode for each conductor. Where losses mix the modes, there are equal sections with lumps
between them (Strang splitting), as many as a comparison with the exact scattering matrix asks for; all sections share the values
of one kernel. Small signals use that exact matrix, which doubling a very short piece gives, and their noise follows from
the theorem of Bosma. `.hb` takes the same terms at every product. Shooting cannot, as the past of a line is no state
of finite size, so `.pss` and `.pnoise` of circuits with lines use harmonic balance. A changed parameter compiles the netlist again, since the memory depends on it. The lines of PSpice and HSPICE become these.

Lines without losses are wires at rest. In a closed loop of them one equation follows from the others, so the sum of the fluxes around the
loop goes into it (`ring`): the voltages in the equations of a loop add up to zero, which leaves the flux as the only thing that can
solve them, and no voltage changes. A resistance in proportion to the inductance, as the strips have over time, would also do, but it
hides a short circuit across a voltage source.

**Microstrip.** The code models `mlin` and `cpmlin` give an impedance, a delay and a loss that depend on the frequency. At each
frequency that is a line with `R/L = G/C`, so `R = aZ`, `L = ZT`, `G = a/Z` and `C = T/Z` lead to the same telegraph equations, stamps
and noise as every other line. Two equal strips are an even and an odd wave. `msopen` is a capacitance that depends on the frequency.
Over time the strips are lossless lines with the values at rest, or wires, as in ngspice: a causal response of the published
formulas would need a fit. The formulas come from the papers of Hammerstad and Jensen, Wheeler, Schneider, Kirschning and Jansen,
Kobayashi, Yamashita, Getsinger, and Pramanick and Bhartia, and are named where they stand in `ohmic-event/src/microstrip`. Where ngspice, measured as a
program, gives other numbers than these papers, Ohmic follows the papers, and the
[differences](guide/differences-from-ngspice.md#different-results) say by how much.

The skin effect is `rs sqrt(s / pi)`. The losses of a dielectric are a sum of relaxations in closed form whose real part is the law
of the HSPICE manual, so one causal law serves every analysis. Their responses have no closed form: a numerical inverse Laplace
transform on a parabola through the saddle point (Weideman and Trefethen, Math. Comp. 76, 2007) fills a table of polynomials
over the logarithm of time, and the recursive convolution stays as it was, so that a step costs the same at any time. What the modes share sits in the lumps
between the sections, as relaxations with one state each. Single relaxations (`WP`), other functions of `s` in PSpice, and
S-parameters of a `W` are still errors, and so is `FSMODEL`, whose field solver no public document defines completely.

Tables of a `W` over the frequency are read as the HSPICE Signal Integrity User Guide A-2007.12 and IBIS-ISS 1.0 describe them. Small signals use the
table itself with the exact matrix. Over time a table needs a causal line, and vector fitting (Gustavsen and Semlyen, IEEE Trans. Power Delivery
14, 1999) can give an active one. So the rates of the relaxations lie on a fixed grid, and least squares with matrices that must not have negative
eigenvalues (Foster 1924 for the form; Boyd and others 2011 for the method) gives their sizes: one minimum, and passive whatever
the table says. The relaxations are further singularities on the negative real axis for the inverse transform, which stays as it was but for a wider parabola
beside a strong one.

**Classic transistors.** The levels 1 to 3 and 6 differ in the equations of the channel alone, one module each, and share junctions, series
resistances, gate charge and noise. They were written from the published descriptions and from measurements of the ngspice program. A
further level needs a new variant of `Channel`. Level 9 has no equations of its own: ngspice gives the results of level 3.

**VBIC.** The bipolar transistor of level 4 and 9 was written from the published descriptions by McAndrew and others, who call the model
public domain, and from measurements of the ngspice program. Seven controls, six voltages and the temperature, carry the
derivatives; each branch keeps the few that it depends on. The derivation of the reach-through parameter `vrt` was not found outside
published code, so it is an error.

**Vendor cards.** A survey of 52,473 diode and 21,883 bipolar cards in a public collection counted the parameter names that Ohmic did
not know. The frequent ones with a published meaning now act: quasi-saturation (`rco`, 252 cards), `ibvl`, `nbvl`, `tikf` and `tbv2`. The breakdown
of LTspice transistors (`bvcbo`, `bvbe` and others, 21 cards), whose equations are not published in its help, has no effect, with a warning. `xcjc2` and `xcjs` are still errors.

**Parker and Skellern.** The JFET of level 2 follows the equations in the PSpice manual. The averages behind drain lag and heat are
unknowns of the circuit with `x + τ dx/dt = target`, so `.ac`, `.noise`, `.tran` and the steady-state analyses need no code for
them. ngspice settled what the manual leaves open or states otherwise: three signs and two defaults.

**Devices of PSpice.** The IGBT `Z` and the GaAs transistor `B` follow the PSpice Reference Guide of 31 May 2000. For the IGBT it gives only a part
of the equations; the others are in the papers of Hefner, mostly public on the pages of NIST. Level 2 of `B` shares the equations of the MESFET,
level 4 those of Parker and Skellern. Open are TOM-3 (level 6), which this guide does not have, the p-channel IGBT and the
current below threshold of LTspice, whose equations its help does not give, and a comparison with PSpice itself.

**BSIM.** Inverters and ring oscillators with cards of our own [match ngspice](guide/accuracy.md#bsim-transistors).
The unchanged libraries of SKY130 and GF180MCU load as well. All bins of their 1.8 V and 3.3 V transistors, an inverter and a
ring oscillator [match ngspice](guide/pdk.md#agreement-with-ngspice), which M3 asks for. The library of IHP
SG13G2 [does so too](guide/pdk.md#ihp-sg13g2), with its models in Verilog-A.

**BSIM on an insulator.** One device serves the levels 10 and 55 to 58: nodes, body contact, self-heating, noise. What differs, currents and
charges, is behind the trait `Law`. Level 57 is a card for the equations of BSIMSOI 4.4 with the differences of the older release; 55 and 56 have
equations of their own.

**HiSIM2 and HiSIM_HV.** The equations are those of the files of Hiroshima University and STARC that ship with ngspice, with derivatives by dual numbers and the
steps of the original smoothed. HiSIM_HV 2.2.0 has the same terms and shares the surface potential, the noise and other parts. Its own are a
drift region, self-heating and a substrate node. Version 1.2.4 has [other terms](#decisions-for-the-owner).

**HICUM Level 2** is Verilog-A. The authors publish the source of 2.34 under free terms; the step to 2.4.0 follows their release notes and their
manual. It gives the results that they publish for 2.4.0. Open are quantities such as `@q1[gm]`; the currents are there.

**MESFETs and HFETs of Shur.** The currents follow the AIM-Spice Reference Manual of the authors. It leaves out how a MESFET stores charge and all of
level 4. Measurements of ngspice showed that these are the capacitances and the channel of their HFET, which the manual has.

**Digital devices of PSpice.** The gates, flip-flops and latches `U` [run on the event engine](guide/pspice-digital.md)
of the XSPICE models, with their own strengths, delays and rules for unknown levels. Where a pin is on an analog node,
the subcircuit that the I/O model names goes in between, or a simple one of our own. A stimulus is a small program with
its loops, not a table of edges. The parts of digital libraries are [expressions, delays from pin to pin and
limits](guide/pspice-digital.md#parts-of-a-library): each device is one model on the event engine, whose names are
resolved when the netlist is read. Violated limits are warnings of the analysis; hazards are not followed to other
parts. Memories keep their bits in the same pages as `d_ram`, and an unknown address stands for all words that it may
mean. The converters take part in the steps of the analog side: an `ADC` samples while the status waits, and a `DAC` is
a bridge with straight lines. Transfer gates make groups of nodes that are resolved together, in the way of switch-level
simulation (Bryant, 1984); on an analog node they become analog switches. All of this was written from the manuals of
2000. The PSpice A/D Reference Guide of version 16.5 forbids the use of its contents for like products, so nothing comes
from it.

**Dialects.** Netlists for HSPICE, PSpice and LTspice are read as far as the devices exist. A
[parity table](guide/dialects.md) lists what works, each row with a test, and names what does not.
Transfer functions become states with charges, scaled by the Newton polygon of the denominator, so that every
analysis takes them as it takes a capacitor. A factor `exp(-s*T)` is a line without losses between two sources. Other
functions of `s`, and tables over frequency in `.tran`, would need a convolution with a response that nothing makes causal, and
are errors. For small signals, tables and `hertz` add to the entries of `G + j omega C` through `DeviceModel::dispersion`.

**Expressions with a memory.** `ddt` and `idt` in the expression of an element become unknowns with equations of their
own, `y - dx/dt = 0` and `dy/dt - x = 0`, so that only the engine integrates. The trapezoidal rule has no damping for
the first kind, whose result is the rate itself, so these rows alone have the backward differentiation of second
order. Capacitors and inductors whose value is an expression rest on them; those with a charge or flux are charges
themselves.

**Outputs.** What `.save` and `.print` compute is a program with the unknowns and device quantities as inputs. Small signals
use the same program with complex numbers. Whether every step has a complex value is decided once, when the netlist is read, so
that a function of real numbers is refused and not applied to a real part.

**Server.** `ohmic-server` answers HTTP requests over the session API. A netlist from the network is
not trusted: file access goes through one trait, `NetlistFiles`, and compiling as well as simulating
has limits and can be stopped. Server-Sent Events carry live results, because news only flows to the
client, plain HTTP passes proxies, and a client can continue after a break.

**Web page.** `ohmic-wasm` compiles the session API to WebAssembly, and `web` puts a schematic editor, a netlist
editor and an oscilloscope around it. GitHub Pages serves it as static files and cannot send the headers that shared
memory needs, so there is one thread: a simulation runs in a worker, and stopping it ends the worker. The page has no
scripts and no sweeps on several cores. The editor also draws netlists: the compiler takes a netlist
apart, and the page places and wires the parts; a second reading of the drawing checks that nothing changed.
Every example deck is compared with the native program.
The drawing can show its currents as moving charges. For this the engine reports the current into every terminal when
`LoadContext::terminal_currents` asks for it: a second set of the devices, in which every terminal is a node of its own,
is evaluated once more at each finished point. The results stay the same bit for bit, and no source of 0 V is added.
`.github/workflows/pages.yml` tests the page for every pull request and publishes it from `main`.
The drawing has [sliders](guide/browser.md) for its values, gates, flip-flops and blocks with Verilog. The oscilloscope compares
a run with one that was kept, and the page has a layout for phones.
The lessons of the [tutorial](tutorial/README.md) run on their pages by themselves, with sliders, steps to try, questions that the
simulation checks, and voltages and charges on the drawings. Two of the five courses take a [board](tutorial/boards/drawing.md) and a [chip](tutorial/chips/open-pdk.md) from start to end. Comments in the Markdown describe all of these, and the tests run them.

### KiCad and IBIS

Milestone M9. The first two steps of KiCad are built, see [the guide](guide/schematics.md#kicad). Each step is useful without the next one.

*KiCad.* Its simulator uses ngspice as a library, so whoever draws a board there cannot choose Ohmic. The source of KiCad is under the GPL and is not read; the
documents of its file formats and its programs are enough.

1. Done: the netlists that KiCad exports for SPICE run as they are, with `/gnd` as ground, its names of nets, and the models that its symbols
   bring along. They need no dialect of their own: they are netlists for ngspice, and the title on the first line tells them apart. The demos of KiCad 9.0.7 and drawings of our own
   for each kind of model of the symbol editor were [exported and compared](guide/schematics.md#how-it-was-compared) with ngspice 47.
2. Done: `ohmic run board.kicad_sch` reads the schematic itself, with its sheets, the simulation fields of its symbols, and the analyses in its texts and in the workbook. Messages name
   the symbol and the sheet. What cannot be simulated is an error or a warning. The page in the browser opens such files, too. `tools/compare_kicad.py` checks the netlists against
   those of KiCad and is to be repeated with KiCad 10. Open: libraries inside the drawing, and the warning `W1504` for nets with two names, which also comes
   where KiCad connects them as they are drawn. Of 5500 drawings of two to four sheets with few names at random, KiCad connects 1124 in another way, each with the warning; 2933 others have it
   too. Rules for fewer warnings that we tried were wrong for some of these drawings. It takes the order in which KiCad follows the names, which its documents do not give.
3. Results at the place where the board is drawn. Studied, not built:
   - Plugins of KiCad 9 and 10 speak to the running program through its [IPC interface](https://dev-docs.kicad.org/en/apis-and-binding/ipc-api/for-addon-developers/), which has only the board editor there. The documents promise the
     schematic editor for KiCad 11. A plugin is a Python package or any program with a `plugin.json`, so `ohmic` could be one.
   - KiCad can show voltages and currents on the drawing, but only those of the operating point of its own simulator. We found no documented way to hand it other numbers.
   - What works today: the schematic editor starts an external simulator after an export of the netlist (`ohmic run "%I"`), and a list of parts can start any program. Neither gets an answer back into the drawing.
   - So the next step is outside KiCad: `ohmic` or the page in the browser watches the saved `.kicad_sch`, simulates after each save, and shows the results with the names of the nets. A plugin
     that writes voltages beside the wires has to wait for KiCad 11.
4. Ohmic in place of the ngspice library inside KiCad. The [interface for C](library/c.md) exists, but KiCad calls the functions of ngspice: a layer with
   their names and callbacks is missing, and nobody has decided on it. Xschem and
   Qucs-S would gain from it, too.

*IBIS.* Makers of digital chips describe their pins with tables of currents and waveforms, not with transistors. Reflections, crosstalk and ringing on a board
need them. The specification is public. ngspice does not read these files. The first four steps are done, see [the guide](guide/ibis.md).

1. Done: a reader for `.ibs` files that treats them as untrusted, with places in its messages: components, pins, packages, models and model selectors, for typical,
   weak and strong parts.
2. Done: inputs, outputs, three-state and open-drain buffers as elements of a netlist: tables of the transistors and the clamps, `C_comp`, the package, and the
   switching from the waveforms of the file. The syntax follows the `B` elements of HSPICE as far as its manual describes them.
3. Done: the waveforms in a file come back at the loads for which they are given, and a buffer whose tables we compute from transistors behaves like
   these [on other loads and lines](guide/accuracy.md#buffers-from-ibis-files). Two examples, and a [lesson](tutorial/board-signals.md) with a driver, a line and a receiver.
4. Done: [pairs of differential pins](guide/ibis.md#two-pins-as-a-pair) with their delay and a resistor between them, also from the symbols of KiCad. Against transistors, two separate outputs are
   well described, and one that steers a current only [at its usual load](guide/accuracy.md#pairs-of-pins).
5. Later: `[External Model]` in SPICE and Verilog-A, packages with coupling, submodels such as bus holds, driver schedules, and the current
   of the supply from `[Composite Current]`. The compiled models of IBIS-AMI are machine code and stay out.

[The order of the next rounds](#order-of-the-next-rounds) says what lies between the first step of KiCad and IBIS. The other steps of KiCad follow.

### Order of the next rounds

Decided in December 2026. The goal is a simulator that open tools for boards and chips can build on: KiCad and Xschem draw, KLayout and Magic do the layout,
OpenROAD builds digital chips, and Ohmic simulates. It is connected to them and does not replace them.

1. **Specifications with corners and yield** (M11, [done](guide/specifications.md)). A text file names measurements with their limits, such as a gain above 60 dB, and the corners, temperatures
   and random variations in which they must hold. The answer is pass or fail for each, the worst case, the yield with its uncertainty, and an exit code. It
   builds on [`ohmic sweep`](guide/command-line.md#sweeps), and helps boards and chips alike.
2. **Netlists of KiCad and Xschem** ([M9](#kicad-and-ibis), [done](guide/schematics.md)). Xschem is the usual editor for SKY130 and IHP. Its netlists run as they are, tried with
   the test drawings of three PDKs. Open: the diode parameter `rsw` of IHP.
3. **Parasitics from the layout, and speed on large circuits** (M12). Netlists that Magic and KLayout extract, files in DSPF and SPEF, and a reduction of
   their resistors and capacitors with a known error are [done](guide/layout.md) ([design](../crates/ohmic-parasitics/DESIGN.md)). Loading and solving take
   [less time and memory](performance.md#large-circuits) at 100 000 parts, and the time steps of a [counter of 72 cells](performance.md#a-counter-in-sky130) with its wires from OpenRCX
   take less time than in ngspice for SKY130, and also [for IHP](performance.md#the-same-counter-in-ihp-sg13g2), whose transistors are in Verilog-A. Larger designs were [tried](guide/layout.md#larger-designs-from-openroad): 351 and 1307 cells of SKY130 and 487 of IHP
   run with the registers of their source, but 5406 cells do not run in a useful time. Three corners and one analog block agree with ngspice. The [memory](performance.md#memory-of-large-circuits) is about that of ngspice, and up to 1.5 times it with transistors of BSIM4; [long runs](performance.md#long-runs-and-equal-transistors) write their values at once.
   Open: designs of thousands of cells, for which factoring, the operating point and [memory](performance.md#larger-layouts) grow too fast, the memory of design kits, and what the
   [guide](guide/layout.md#what-is-missing) lists.
4. **Characterising logic cells** (M12, [done](guide/characterization.md)). Delays, slopes, energy and setup and hold times of a cell over loads and slopes, written as a Liberty file and compared
   with those that the open PDKs ship. Gates have the same delays in ngspice, so what differs lies in the netlists, which lack wires, or the models. A counter goes through
   OpenROAD with such a library, and its [delays and power](guide/characterization.md#in-openroad) there are close to those of its transistors. Larger blocks have been [compared](guide/characterization.md#larger-designs), too. Open: current source
   models, and cells with three states or several stored bits.
5. **IBIS** ([M9](#kicad-and-ibis), [done](guide/ibis.md) for single pins and pairs), then an **optimiser** that finds values of components for a specification file ([done](guide/optimization.md); open: the yield as a goal, and compromises between several measurements), then **RF** ([M10](#harmonic-balance-and-load-pull-what-is-open)).

[Losses and safe operating areas](guide/losses.md) of every device are done. Open: avalanche energy, pulses that repeat, and a limit for the power of resistors.

[Which part matters most, and what if one fails](guide/what-if.md), is done: `ohmic rank` changes each part within its tolerance and sorts the parts by their effect on every measurement, and `ohmic faults` opens and shorts one part
after the other. Open: two faults at once, shorts between parts that are not connected, failure rates, tolerances that go together, and a page in the browser.

The [package for Go](library/go.md) on top of the [interface for C](library/c.md) is done, with specifications, the comparison of layouts, and rows during a run. Open: compiled libraries to download, the tags `go/v0.x.y` that give it versions, value change dumps, rows of a sweep while they are computed, a limit on threads for all calls, and a test on Windows.

Later, without an order: noise in transient
analyses for the jitter of clocks, aging, voltage drop and electromigration. Comparisons with measured circuits fit in at any time, as soon as there are measurements.

The gain of a feedback loop in one statement, `.stb`, is done ([guide](guide/analyses.md#loop-gain)). Open: whether a circuit with delays or more than 200 unknowns is stable, and loops
around a periodic steady state.

### Layout against schematic: last, and nice to have

LVS checks that a layout is the circuit of its schematic. It is M13, the last milestone. Both steps are done. For the approval of a chip, Netgen, Magic and KLayout do it.

1. **Compare two netlists:** the schematic and the one that Magic or KLayout extracted. The same devices, sizes and connections whatever their names, with parallel and series devices joined and pins that can be
   exchanged. A difference names the net or the device on both sides. Done: [`ohmic lvs`](guide/lvs.md) ([design](../crates/ohmic-lvs/DESIGN.md)), with the verdicts of Netgen on random circuits and on the cells of
   SKY130, and those of KLayout on random circuits. [Cells that repeat](guide/lvs.md#cells-that-repeat) are compared once if that proves a match, and a rule names pins that can be exchanged.
   [Structural Verilog](guide/lvs.md#schematics-in-verilog) with libraries of cells can be the schematic, and the verdict names what it does not cover. [Black boxes](guide/lvs.md#cells-as-black-boxes) are compared by their pins, also in layouts. Open: comments of CDL with a
   meaning, stacks of transistors that a layout divides in another way, and cells compared once where something differs.
2. **Find the devices in a layout:** read GDSII and OASIS, and recognise transistors, resistors, capacitors and their nets from the layers of a PDK. It needs an engine for shapes and rules for each PDK, which is most of the work.
   Done: [`ohmic extract`](guide/lvs.md#layouts) ([design](../crates/ohmic-extract/DESIGN.md)) for SKY130, GF180MCU and IHP SG13G2, checked against Magic, KLayout, the netlists of the foundries, a routed
   block and a whole chip. Open: devices that it [refuses](guide/lvs.md#layouts), such as those against static discharge, and a shorter list of differences in large circuits.
   An [independent test](guide/lvs.md#an-independent-test) against Netgen, Magic and KLayout found shorts that passed. They are repaired, and a DRC or a second program is still needed.

A wrong "it matches" can cost a chip, so the proof comes first in each step: layouts with known mistakes, and the verdicts of the other tools on the same files. If in doubt, the answer is that they do not match. Checking the
rules of a foundry for shapes (DRC) stays with KLayout and Magic.

### Harmonic balance and load-pull: what is open

`.hb` with one and two tones, `.pss`, `.pnoise`, load-pull, small signals between harmonics and modulated signals work ([design](../crates/ohmic-rf/DESIGN.md)). Milestone M10 has what they lack, in this order:

1. Transfer functions between harmonics, `.pac` and `.pxf`, are done ([guide](guide/analyses.md#small-signals-around-a-steady-state)). Open: oscillators, and S-parameters between harmonics.
2. Load-pull with two tones and tuners from files are done ([guide](guide/analyses.md#two-tones)). Open: the losses of a tuner and values between two measured tuner positions.
3. Transmission lines in `.pss`, `.pnoise` and oscillators, and in noise with two tones, are done by harmonic balance ([guide](guide/analyses.md#noise-by-harmonic-balance)). Open:
   the stability of such a state.
4. Harmonic balance for circuits with sharp edges in many places, such as dividers and long chains of inverters. Its linear solver needs a preconditioner
   that knows how the matrix changes over time. Shooting for circuits with thousands of charges belongs here, too.
5. Two tones in oscillators, and more than two tones. Whether a state found by `.hb` is stable.
6. Modulated signals are done ([guide](guide/analyses.md#modulated-signals)). Open: other kinds of modulation than BPSK and QPSK, oscillators whose frequency a slow signal moves,
   transmission lines, and noise.

ngspice 47 has none of these, so the proof is theory, long transient analyses, and both methods against each other.

### Devices from other crates

A device can give its unknowns and their equations a size of their own ([guide](library/devices.md#other-unknowns)). Open:

- Natures of Verilog-A with an `abstol` of their own do not use it. Nor do the temperatures of the devices of Ohmic, which gain nothing: a power MOSFET, a
  HiSIM_HV transistor and a diode that heat themselves took as many iterations with a size as without.
- Direct solutions scale the rows of a large matrix and not its columns, so a tiny unknown gets rounding errors of the voltages in one solution. Newton's method removes them.

### Coverage of the ngspice manual

[The manual of ngspice, item by item](ngspice-manual.md) has a verdict for each of its elements, statements, commands and variables, and small netlists in both
programs decide on it. `just ngspice-manual check` runs them again. What Ohmic lacks is an error or a warning there. Still open, the most useful first:

- Devices: soft recovery of diodes (`vp`).

Left out for now: `.incpslt`, because subcircuits, expressions and models all follow the one dialect of a netlist, and sound files.

The rest are messages and variables of the terminal, the drawing windows and the raw files of ngspice.

### Classes and random values in SystemVerilog

A study for a decision, from December 2026. Nothing of it is built: `class`, `rand`, `constraint`, `virtual` and `randomize` are errors that name themselves.

*Who needs it.* A search in the test benches of seven open projects, by file. OpenTitan is apart, since it has most of the files, and three of four use UVM:

| | Files | Without classes, UVM, random fields and `virtual` | `class` | UVM | `rand`, `randomize` | Virtual interfaces | `covergroup` |
| --- | --- | --- | --- | --- | --- | --- | --- |
| OpenTitan | 2769 | 587 | 1903 | 2166 | 747 | 271 | 81 |
| Ibex, CVW, Caliptra, and `axi`, `common_cells` and `common_verification` of PULP | 595 | 279 | 228 | 276 | 78 | 35 | 12 |

So about half of the files outside of OpenTitan ask for nothing more than what works now, as far as these words tell. Most of the rest wants UVM, whose
library has 86,000 lines in its present version. No file was run: other gaps can stop those of the first group.

*What it takes.* The first round of SystemVerilog, the language for designs, added 6800 lines to `ohmic-verilog/src`, and the round for test benches 8900. Measured by these:

| Part | Changes | Lines, estimated | Rounds |
| --- | --- | --- | --- |
| Classes: fields, methods, inheritance, `virtual` methods, static members, parameters | The parser; types of handles in `elaborate/data.rs`; objects beside those of mailboxes, with a way to free cycles. Tasks are written out at each use today, so a `virtual` task that waits needs a stack of calls for each process, in `machine/thread.rs` and `step.rs`. That stack also gives tasks that call themselves | 5000 to 7000 | 1 |
| Virtual interfaces | A signal that a value chooses, in `select.rs`, in events and in clocking blocks. Of little use without classes | 1000 | a part of the above |
| `rand`, `constraint`, `randomize`, `dist` | A solver, see below, and expressions translated for it | 3000 to 4000 | 1 |
| `covergroup` with bins and crosses | Counters, and a report | 1500 | a part of the above |
| UVM | All of this, a macro processor and an elaboration fast enough for its size, `$cast`, `uvm_hdl` without C, and years of details on which it relies | open | 2 or more |

*The solver.* The standard asks for every solution with the same probability. A SAT solver finds one, not a fair one. Decision diagrams count all solutions and
so choose fairly, but grow without bound for products of wide numbers. Both exist in Rust on crates.io, last looked at in December 2026: `batsat`, `splr`
and `varisat` for SAT (the last one unchanged since 2020), `oxidd` and `biodivine-lib-bdd` for diagrams. Their licences, their use of `unsafe` and their size in WebAssembly have not been checked.
We found no solver for vectors of bits in pure Rust; `easy-smt` starts another program, which a page cannot. Ranges, `inside`, sums and comparisons of fields up to 32 bits fit into diagrams, and a
product would become an error with a limit on their size.

*Recommendation.* Stop here until a user has a test bench with classes and an analog circuit. Someone who writes a new bench for a circuit can do it with what there is: structures, queues,
mailboxes, assertions and `$urandom_range`. If classes come, then as one round without random solving, with virtual interfaces and the stack of calls. Random
values come after that, on diagrams. UVM should not be a goal: large benches of digital chips run in simulators that compile them, and an interpreter beside a SPICE matrix does not help them.
The user decides.

### Coverage of the ngspice examples

A survey of all 602 files in the examples and regression tests of ngspice 47 that end in `.cir`, `.sp`, `.net` or `.spice` or hold a
script, also those that are only parts of a netlist. [The examples of ngspice](ngspice-examples.md) lists each with the results of both
programs and the cause of every difference. "Runs" means that the program ends without an error message, within 60 s now, and within 12 s for
Ohmic at the first counts.

| Outcome | First count | Second count | Third count | Fourth count | Fifth count | Now | ngspice |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Runs, of 602 | 109 | 119 | 235 | 284 | 377 | 419 | 363 |
| Stopped after the time limit | 1 | 1 | 25 | 30 | 13 | 9 | 14 |

Both run 328 of the netlists, Ohmic alone 91, and ngspice alone 35. The machine was busy, so numbers near the time limit vary by about five.

387 netlists give results that `tools/compare_decks.py` can compare, also some that end with an error message in one program.
237 of them agree within 1 % of the range of each signal, and 150 differ. The causes of these, and of what cannot be compared:

- Faults of Ohmic: 8, in 14 netlists. All are repaired; the page lists them.
- ngspice, in 88 netlists: transmission lines, the time at which bridges and `d_osc` switch, delays of PSpice logic, totals of noise, `.sens` of bipolar transistors,
  and transistors on an insulator, MESFETs and HFETs.
- Both are right in 53: random numbers, the phase of oscillators, circuits with several operating points, and time steps, with
  tighter tolerances as the proof. In two of them the supply currents of both swing from step to step after a corner with the trapezoidal rule. Ohmic ends
  only swings about zero so far.
- Ohmic is less exact in 7. In six large logic circuits [transistors at rest](guide/accuracy.md#transistors-at-rest) move nodes that never switch by microvolts,
  which is more than 1 % of their range. In `op-test-adi.cir` a current swings about the right value after a corner, unless `reltol` is smaller.
- Ohmic lacks something in 13, and says so. Eight of them load machine code with `d_cosim`.

`just ngspice-examples` repeats all of this with an unpacked source archive. It takes more than an hour, because ngspice needs more than 15 minutes for some of the
large circuits, and copies the netlists to a temporary folder. Give it `--compare-seconds 1800`: two of these circuits need even longer in ngspice. `just survey-ngspice` only counts what runs, in about six minutes. A first survey, of
444 netlists with scripts, had found 65 that run.

The first error of the 342 netlists that failed in Ohmic at the third count, by its reason:

| Reason | Netlists | Of these ngspice runs |
| --- | --- | --- |
| Device simulation of CIDER: `nbjt`, `numos`, `numd`. All run since, except where the [design](../crates/ohmic-tcad/DESIGN.md#the-examples-of-ngspice) says otherwise | 57 | 0 |
| An `N` or `A` element whose compiled model is loaded elsewhere, or not at all | 40 | 0 |
| A model that Ohmic does not have: BSIM-SOI, BSIM1, BSIM2 and HICUM built in, MESA and HFET | 38 | 32 |
| Nothing to simulate: a part of a netlist, or a script without an analysis | 35 | 3 |
| Digital libraries of PSpice without their dialect, and nodes that are digital and analog | 26 | 24 |
| A file that is not in the archive or has another name | 19 | 0 |
| A script starts another program, which `--allow-shell` permits | 15 | 7 |
| `d_cosim` and `d_process`, which run foreign programs | 15 | 8 |
| A list or a word without `=` in a model | 8 | 6 |
| The same name for two models | 7 | 4 |
| Everything else, no reason more than five times | 82 | 49 |

Since then Ohmic takes nodes that are digital and analog, models of the same name, texts and words without `=` in models, and names of files in
another case. Of the 82 netlists that only ngspice ran at the fourth count, 40 needed a transistor model that was missing: BSIM-SOI 19, HICUM 10, MESA 7, HFET 2, BSIM1 and
BSIM2 2. All of them load since. The others start programs with `shell`, use `stop`, `resume` and `snsave`, `d_cosim`, `.probe` of powers, diodes with a
thermal node, or oscillators that `.pss` does not solve here. `shell` needs `--allow-shell`, and all but `d_cosim` and those oscillators
work since.

## Parallel work

Interfaces come first, from one author. After that each stream owns its own crates, so streams do
not edit the same files.

| Stream | Owns | First milestone |
| --- | --- | --- |
| Language | `syntax`, `circuit` | M1 |
| Solver | `linalg` | M1 |
| Engine | `engine` | M1 |
| Devices | `models` | M1 |
| Foundry transistors | `bsim` | M3 |
| Results | `results`, `measure` | M1 |
| Terminal | `tui` | M1 |
| Server | `server` | after M1 |
| Web page | `wasm`, `web` | after M1 |
| Command line and docs | `session`, `cli`, `docs` | M1 |
| GPU | `gpu` | M2 |
| Mixed-signal, scripts, Verilog-A, Verilog | `event`, `control`, `veriloga`, `verilog` | M3 to M8 |
| Steady states | `rf` | M4 to M7 |
| Python package | `python` | M4 |
| Go package | `go` | after 0.5.0 |

## Testing

| Layer | Checks |
| --- | --- |
| Analytic | Dividers, RC and RLC responses, diode equation, order of convergence |
| Conformance | For every device and random bias: derivatives match differences, currents sum to zero |
| Golden | Raw vectors from pinned ngspice, compared by numeric tolerance |
| Fuzz | Lexer, parser, expressions, raw files |
| Terminal | Headless Termite snapshots |
| Web page | WebAssembly against the native program on every example; journeys in Chromium |

ngspice is a development tool only. RustSpice's 878 decks are not copied: its authors ask that
they stay out of distributions until their origin is confirmed.

## Risks

| Risk | Response |
| --- | --- |
| A GPU compiler reorders paired arithmetic | Prove it before building on it; otherwise single precision with CPU refinement |
| Vendor-dialect parity has no end | A [parity table](guide/dialects.md); every row that says yes has a test |
| Interfaces frozen too early | Prove them with a diode, a capacitor and MOS1 before fanning out |
| BSIM with automatic derivatives is slow | [Measured](performance.md#bsim-transistors): as fast as ngspice on one thread, and [with several](performance.md#large-circuits) |
| Model licences | Record source and terms for each model; never copy the GPL or LGPL parts of ngspice |

## Decisions for the owner

| Question | Default until decided |
| --- | --- |
| Name | `ohmic` |
| Licence | MIT OR Apache-2.0, as in Termite |
| Load compiled Verilog-A models | No. Their source is compiled by our own `ohmic-veriloga` |
| BSIM1 to BSIM4 and BSIMSOI | Derived from Berkeley's code under its terms, all in `ohmic-bsim` |
| HiSIM2 and HiSIM_HV 2.2.0 | Derived from the files of Hiroshima University and STARC under their terms, in `ohmic-hisim` |
| An interface for C | Built, in `ohmic-capi`, the one crate that may have `unsafe` |
| The functions of `libngspice` on top of it, which KiCad needs to use Ohmic in place of ngspice | Not built |
| HiSIM_HV 1.2.4, whose terms add a prescribed notice, duties on export and a promise about patents | Left out |
| CIDER, SOI3, NDEV, Tcl, X11 plots | CIDER in rounds: one dimension, two dimensions and MOS are done, files with the inside of devices are left. The others left out |
| Classes, random values and UVM in SystemVerilog | [Not built](#classes-and-random-values-in-systemverilog) until a user has a test bench that needs them |
