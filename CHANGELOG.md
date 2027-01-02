# Changes

Versions follow [semantic versioning](https://semver.org). Before 1.0 a change of the second number, as from 0.1 to 0.2, may break programs that use
the crates. All crates have the same version.

## 0.6.0

Ohmic for programs in C, C++ and Go, and the comparison of a layout with the netlist that place and route writes. It is still an early version: check results that matter with a second simulator or a measurement. Ohmic has not been
compared with measured boards or chips.

Netlists for ngspice that load compiled models run unchanged if the kit has the Verilog-A sources. Ohmic still loads no compiled model.

Some programs in Rust have to change, see [Changed](#changed). The current in the body diode of a power MOSFET now counts for `id_max`, so a circuit can exceed a limit that it kept before.

### Added

- The [interface for C and C++](docs/library/c.md) checks specifications (`verify`), searches for values (`optimize`), and has `rank` and `faults`. The results are structs, with the document of `--json` beside them.
- `ohmic_compare` compares a layout in GDSII or OASIS, or a netlist, with its schematic, from files or from memory, as `ohmic lvs` does. `ohmic_extract` gives the circuit of a layout.
- `ohmic_circuit_run_rows` passes rows on to a function of the program while they are computed. The function can stop the run, which keeps the rows so far. The rows can also go straight to a raw file, without staying in memory.
- A [package for Go](docs/library/go.md): netlists, sweeps, rows during a run as an iterator, live simulations, specifications and the comparison of layouts, with a `context.Context` that stops them. It is built from source, on top of the interface for C.
- `pkg-config` knows the static library as `ohmic-static`.
- `tools/xcframework.sh` makes an xcframework of the static library for macOS, iOS and the simulator of iOS, with a module map for Swift. See [the guide](docs/library/c.md#on-macos-ios-and-ipados), which also says what the library does [in a program that owns the process](docs/library/c.md#in-a-program-that-owns-the-process).
- `ohmic_limit_threads` in C and `ohmic::limit_threads` in C++ set the most threads for every call of a program.
- Rust has `with_threads`, `Session::shares_work` and `STACK_BYTES`.
- The crate `ohmic-report` has what the command line and the interface for C share.
- Programs in C, C++ and Go can use `$NAME` of the environment in the names of files of a netlist, as on the command line.
- `osdi` and `pre_osdi` in a script, `.osdi` and `.pre_osdi` in a netlist and `osdi` in `.spiceinit` all read the Verilog-A source of the same name, beside the compiled file or in a folder `verilog-a` of the kit, if the netlist uses
  the model. A note says which file it was. A missing source, or several that fit, give the warning `W0404` with the places that were searched. A source of another version than the compiled file gives other results without a
  message. See [the guide](docs/guide/verilog-a.md#compiled-models).
- This works in all commands, in the terminal interface, in Rust and Python, and with `.osdi` on the server and in the browser, which look only among the files that a netlist may read there.
- `ohmic tui` reads the `.spiceinit` beside the netlist, and `$NAME` in the names of files, as `ohmic run` does. Python now replaces `$NAME`, too.
- Python has `Circuit.notes`. Rust has `Loaded::notes`, `Messages::notes`, `NetlistFiles::folders_in`, `compiled_models` and `source_of`.
- `ohmic lvs` compares a cell that both netlists call many times only once. A million transistors in 1000 calls of one block take 0.1 s and 36 MB instead of 9 s and 1600 MB. The verdict and the numbers are those of the
  flat circuits, and if something differs, these are compared as before. `--flat` always does so. The output, the JSON (`compared_once`), C and Go name the cells. See
  [the guide](docs/guide/lvs.md#cells-that-repeat). For programs in Rust: `ohmic_lvs::compare` does this, `compare_cells` also returns the cells, and `compare_flat` is the comparison as it was.
- `.permute NAME PIN PIN...` in a file with rules for `ohmic lvs` names pins of a device or a black box that can be exchanged, by number or name. It is an error for a cell whose inside is compared. See [the guide](docs/guide/lvs.md#pins-that-can-be-exchanged).
- `ohmic lvs` reads the netlist in Verilog that place and route writes as the schematic, without a conversion: modules, buses, `assign` between nets and instances. Behaviour is an error with its line. `--library` gives
  the cells in SPICE, CDL or Verilog, and can be repeated, also for a schematic in SPICE. `.supply` in a file with rules connects supply pins and constants that the Verilog does not have. A supply pin that would stay open is an
  error. See [the guide](docs/guide/lvs.md#schematics-in-verilog). C has `libraries` and `library_count`, C++ `libraries`, and Go `Libraries`.
- `ohmic lvs` names in the line with the verdict what a match does not cover: the inside of black boxes, devices that a rule leaves out, and orders of pins that were guessed. JSON and C have `not_checked`, and Go `NotChecked`.
- `--black-box 'sg13g2_IOPad*'` for `ohmic lvs` and `ohmic extract` compares or writes only the pins of a cell, also of one in a layout that has devices which Ohmic refuses, such as the pads of a chip. `.black_box` in a file with
  rules does the same. What lies over the border of such a cell and could make the answer wrong is an error or a warning. See [the guide](docs/guide/lvs.md#cells-as-black-boxes). C has `black_boxes`, `black_box_count` and
  `not_checked` of an extraction, C++ `black_boxes`, and Go `BlackBoxes` and `Extraction.NotChecked`.
- For programs in Rust: `ohmic_lvs::read_verilog`, `ohmic_verilog::wiring`, `Parsed::read_with_libraries`, and `further` of an `Extraction`, which are the labels of a net beside its name.
- `tools/bench_lvs.py` measures `ohmic lvs` for blocks that repeat.

Programs in C that were compiled with 0.5.0 run without a change, and `OHMIC_ABI_VERSION` is still 1.

### Changed

- `ohmic lvs` also says that nothing was compared after errors in a file with rules.
- `.osdi` in a netlist was an error, and is none if the model has a source or is not used.
- A source that lies in a folder above the compiled file, and not in one named `verilog-a`, is no longer taken for `osdi` in `.spiceinit`. The guide never promised it.
- For programs in Rust: `Loaded` and `Messages` have the new field `notes`.
- For programs in Rust: `ohmic_lvs::Netlist` is made by `Netlist::new`, as more fields can come, and `Report` has the new field `not_checked`.
- `swap=yes` is an error in the rules of `ohmic lvs` for cells, diodes and bipolar transistors. It had no effect there; use `.permute`.

### Fixed

- Functions in Verilog-A that call each other, each with a deep expression, could overflow the stack and end the program. More than 700 statements, expressions and functions inside each other are now an error.
- The threads of a sweep have 8 MiB of stack in place of 2 MiB, as such models needed more in a debug build.
- Tens of thousands of models that follow from each other with `ako:` overflowed the stack. More than 100 are now an error.
- In a debug build of the library for C, deep expressions in `.meas` overflowed the stack of a calling thread with 512 KiB.
- The package `ohmic` of `pkg-config` named libraries for `--static` that macOS does not have.
- The value of three or more resistors in a ring that touches the rest of the circuit at one net depended in `ohmic lvs` on the order of their nets, so equal circuits could be a mismatch.
- A subcircuit that calls itself twice is an error in `ohmic lvs` at once. Before, the program did not end.
- `-o` could write over a file that the netlist reads: `ohmic run` and `sweep` over an included file or a model, `ohmic netlist` over the drawing, and every command over the contents of a memory, `.spiceinit` and hard links of any input.
  So could the files that scripts and models write, also over results from `load`. It is an error before anything is written, and earlier results in another `-o` of the same command stay. For programs in Rust: `NetlistFiles::read_so_far` and `RememberedFiles` tell which files were read.
- `ohmic verify` refused a netlist with the values that `ohmic optimize -o best.inc` had written for an element, with the same specification (`E1203`). Now it checks them, and `ohmic optimize` starts from them.
- `ohmic tui` left out `stop`, `resume`, `step`, `snsave`, `snload`, `altermod ... file=` and `set notrnoise` of scripts. They work as in `ohmic run`, and the results before and after a pause are one table.
- The warning `W0101` came for a `.control` block with nothing but `osdi` or `pre_osdi`, whose models are used, so that `ohmic sweep`, `verify` and others failed with `--strict`.
- The note that names the Verilog-A source read for a compiled model was missing in `ohmic tui` without a script, in the server (now `notes`), in the browser, and for netlists that `source` loads in a script.
- Schematics of KiCad: the warning `W1504` also came for the name that a net on one sheet gets in the end, where a pin of a sheet has the same name. KiCad connects such a net as it is drawn.
- `id_max` and `.soa` left out the current in the body diode of a power MOSFET, so 10 A there were 0 % of a limit of 5 A. `idr_max` limits the current from the source to the drain apart; it had no effect.
- `reset` and `mc_source` in scripts read the files of the netlist again each time. With the models of SKY130 a round of `reset` and `op` took 0.5 s and takes 0.05 s now, with 100 MB more memory for each different analysis, up to five. Files that
  somebody changed or removed meanwhile changed the circuit or gave an error, unlike in ngspice; `source` reads them again.
- `ohmic compare-lib` did not notice that the outputs `Q` and `QN` of a flip-flop or latch are exchanged.
- `save v(nonode)` in a script gives a warning at its end if no analysis had such a node or result. It had no effect and no message.
- `.save` and `.print` left out currents inside of an element, such as `i(t1#i1)` at the end of a transmission line, as if there were no such element. `save` in scripts took them but gave the same warning.
- `.options dialect=ngspice-hs` in a netlist works. It was an error, although the command line took the name.
- A black box whose pins are `d[0]` in one netlist and `d<0>` in the other was refused by `ohmic lvs`.
- Two pins of a cell at one net in only one of the netlists are listed as a short or an open.

### Validation

- 18 devices of IHP SG13G2, in netlists with `pre_osdi` and the files of the kit, agree with ngspice 47 and its compiled models within 3e-4 of their largest current, except for the known difference of its bipolar transistors in `.ac`. Five netlists that others published,
  up to a phase-locked loop, run unchanged.

- Seven blocks that OpenROAD routed in SKY130, GF180MCU and SG13G2, up to 71,172 devices, match in `ohmic lvs` against their Verilog, as with Netgen. All 288 mistakes that were put into the Verilog are found. Of 72 mistakes in
  layouts both programs find the same 54. See [the guide](docs/guide/lvs.md#an-independent-test).

### Known limits

- The limits of 0.5.0 stay, except for these: `ohmic rank` and `ohmic faults` are in the interface for C, and `.soa` knows the body diode of a power MOSFET.
- The libraries for C, C++ and Go are built from source. They were not tried on Windows. The static library ran in the simulator of iOS, and not on a phone or in an app.
- When no memory is left, the library for C ends the program that uses it.
- From C, a stop does not interrupt the search for the devices of a layout or its comparison. It takes effect before the next step.
- The inside of a black box is not checked, and the verdict says so. Boxes save no time or memory: a small ring of pads of GF180MCU takes almost 4 GB. No chip with pads that was really made was tried.
- OpenROAD leaves unused outputs out of its Verilog. This is a warning of `ohmic lvs`, so `--strict` refuses most large blocks.
- Layouts with devices such as ESD diodes, transistors with an extended drain and Schottky diodes are refused, unless they lie in black boxes.
- A Verilog-A source of another version than the compiled model that a netlist names gives other results without a message.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim` also carry the terms of the authors of their models; see the notice in each.

## 0.5.0

Two questions about the parts of a circuit: which one matters most, and what if one fails? It is still an early version: check results that matter with a second simulator or a measurement. Ohmic has not been
compared with measured boards or chips.

Programs in Rust that fill in every field of `Variation` have to change, see [Changed](#changed).

### Added

- `ohmic rank` tells which part matters most for each limit of a specification, or for every `.meas` with `--all`. It changes each part within its tolerance, which the random functions of the netlist or `.tolerance` in the specification give,
  and prints the worst case, the spread, and which tolerance to tighten first. See [the guide](docs/guide/what-if.md).
- `ohmic faults` opens each pin and shorts each pair of pins, one fault at a time, and lets values drift. It lists the limits and ratings that each fault breaks, what is not known since a pin floats, and the faults that no limit notices.
  `.faults` in the specification sets the resistances and the parts. It helps with an FMEA, but is none.
- Python has `ohmic.rank` and `ohmic.faults`, and Rust `ohmic_session::rank` and `ohmic_session::faults`.

### Changed

- For programs in Rust: `Variation` has the new fields `parts` and `centred`, and `PointOutcome` has `loose`.

### Validation

- 18 faults in a circuit with resistors, coils, a diode, a bipolar transistor, a MOSFET and a subcircuit give the same as netlists that were changed by hand, in Ohmic and within 2e-7 in ngspice 47. The spread of a regulator by `ohmic rank` is within 1 %
  of 20,000 random samples.

### Known limits

- In 7 of the 602 example netlists of ngspice, Ohmic is less exact than ngspice with the default options: six logic circuits in which [transistors at rest](docs/guide/accuracy.md#transistors-at-rest)
  move nodes that never switch by microvolts, and a current after a corner. In 88 ngspice is wrong or less exact, see [the page](docs/ngspice-examples.md).
- The largest layout that runs as a whole has 1307 cells. One of 5406 cells takes too long, and a cell of SKY130 takes 1.9 MB. Circuits with BSIM4 need up to 1.5 times the memory of ngspice, and 487 cells of IHP twice.
- `ohmic optimize` can end at a good result that is not the best. It has one objective, and the yield cannot be it.
- `ohmic faults` is a help for an FMEA and none: it knows no failure rates, no two faults at once, no shorts between parts that are not connected, and no parts that break during a simulation.
- The worst case and the spread of `ohmic rank` leave out what two parts do only together. Neither command is in the page, the terminal interface, the server or the interface for C.
- `.stb` does not know whether a circuit with delays or more than 200 unknowns is stable. Its margins hold for one path of signals.
- `.soa` judges each pulse alone, and not the body diode of a power MOSFET. There is no avalanche energy.
- `ohmic lvs` is a help while you draw, and not the check of a foundry. Nets that only the substrate or a well holds together, pieces that share only a corner and two names on one net are warnings and no
  mismatches; `--strict` refuses them. The [guide](docs/guide/lvs.md#an-independent-test) says what was not tested. Netlists of `ohmic extract` lack the areas of sources and drains, and are not for measuring delays.
- KiCad: tried with version 9.0.7, not with 10. IBIS: no `[External Model]`, coupled packages or IBIS-AMI. Liberty: no current source models, noise or variation tables.
- SOI3 and HiSIM_HV 1.2.4 are left out for their licences. SystemVerilog has no classes, constraints or UVM.
- Programs and compiled models (`d_process`, `d_cosim`, `osdi`) are not loaded. The interface for C is built from source and was not tried on Windows, and the Python package is not on PyPI.

The page on [differences from ngspice](docs/guide/differences-from-ngspice.md) lists what netlists meet in detail.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim` also carry the terms of the authors of their models; see the notice in each.

## 0.4.0

For those who design circuits and not only simulate them: a search for the values of parts, the gain of a feedback loop with its margins, and the losses and safe operating areas of every
device. Transistors in Verilog-A and large circuits need less time and memory, programs in C and C++ can use Ohmic, and the tutorial has courses about a board and a chip. It is still an early
version: check results that matter with a second simulator or a measurement. Ohmic has not been compared with measured boards or chips.

Programs in Rust that use the crates have to change in some places, see [Changed](#changed). Files that `snsave` of 0.3.0 wrote cannot be loaded.

### Added

- `ohmic optimize` finds values of parameters and elements that keep the limits of a specification, and makes one measurement as small or large as possible. `.variable`, `.minimize` and `.maximize` in
  the specification say what to look for, also among the values of series such as E24. Python has `ohmic.optimize`, and Rust `ohmic_session::optimize`. See [the guide](docs/guide/optimization.md).
- `ohmic verify --param NAME=VALUE` takes another value for a parameter of the netlist.
- The command that `ohmic verify` prints to look at the worst point has the options `--add` and `--spiceinit` of the run.
- An interface for C and C++: the crate `ohmic-capi` makes a shared and a static library, with `ohmic.h` for C99 and `ohmic.hpp` for C++20. It loads netlists and schematics of KiCad, runs
  analyses and sweeps, gives results without copying their numbers, and runs a circuit step by step beside your program. CMake and pkg-config find it. It is built from source, and has been
  tried on Linux and macOS, not on Windows. See [the guide](docs/library/c.md).
- `ohmic lvs layout.gds schematic.spice --process sky130` checks that a layout, or the netlist extracted from one, is the circuit of the schematic: devices, connections, pins and sizes, with fingers and strips joined.
  It names the shorts, opens, sizes and devices that differ, and knows devices of SKY130, GF180MCU and IHP SG13G2. For programs in Rust it is the crate `ohmic-lvs`.
  See [the guide](docs/guide/lvs.md).
- `ohmic extract layout.gds --process sky130` finds the devices and wires in a layout in GDSII or OASIS and writes their netlist. It knows SKY130, GF180MCU and IHP SG13G2, and others by a file that says what
  their layers are. For programs in Rust it is the crate `ohmic-extract`. See [the guide](docs/guide/lvs.md#layouts).
- `tools/compare_lvs_layouts.py` compares the verdicts of `ohmic lvs` on layouts with known answers, with Netgen and with KLayout. [The guide](docs/guide/lvs.md#an-independent-test) has the results.
  The mistakes that `ohmic lvs` did not find are repaired: shorts through diffusion over the edge of a well or beside a tap, slots in metal, the metal of the package of SKY130, and resistors with several
  strips. Nets that only the substrate or a well holds together, parameters that a cell does not have, and layers that change a device are warnings.
- An empty `.param`, with which files in CDL begin, is no error.
- `.stb V1 dec 20 1 100meg` measures the gain of a feedback loop at a voltage source in it, without cutting the loop, with its phase margin, gain margin and whether the circuit is stable. See
  [the guide](docs/guide/analyses.md#loop-gain) and `examples/loop_gain.cir`.
- For programs in Rust: `ohmic_session::select_from` keeps the saved signals of a table that it takes, and moves its columns. `select` copies them. `ohmic_results::kept_signals` says
  which signals a `FilterSink` lets through. `ohmic_engine::uses_threads` says whether a circuit has enough slow transistors for several threads.
- For programs in Rust: `Session::run_point_into` runs the analyses at one point, gives a sink every row while it is computed, and keeps only what `.meas` and `.four` read. `SelectSink` lets the
  columns through that `.save` and its relatives name. `FilterSink` has `choose`, for other names in the next tables, and `into_inner`. `TableInfo` has `with_variables`, and `Notes` has `extend`.
- `.losses` adds up what every device loses as heat in `.op` and `.tran`: mean power, highest power with its time, energy, and sums of subcircuits, over the whole time or a window. A balance
  compares them with what the sources give and what is stored. `.ratings derate=0.8` makes a table of how much of every rating each device uses, when, and whether that is too much, with the exit code 3.
  `.soa` adds the safe operating area of data sheets, for a steady state and for pulses. `.meas losses` and `.meas ratings` read both, also for limits. `te_max` works for power MOSFETs with
  `thermal`. See [the guide](docs/guide/losses.md).
- For programs in Rust: `Rated` has `Area`, is no longer `Copy`, and `Rated::Power` has named fields. `Ratings::check` keeps what it saw in a `Watch`. `Layout` has `other_quantity` and
  `flow_equation`, with which a device says that an inner unknown is no voltage, or how the equation of a branch is meant.
- Two courses in the tutorial: [Simulating a board](docs/tutorial/boards/drawing.md) takes a regulator from its drawing in KiCad to its loop gain, yield, best values, heat and a chip on its supply, and
  [Simulating a chip](docs/tutorial/chips/open-pdk.md) a gate from an open process to its corners, wires and a Liberty file for OpenROAD. The lesson about Python has a program in C++.
  `examples/schematics/kicad_regulator.kicad_sch` is the drawing.

### Changed

- Large circuits need less memory: 100,000 elements of a layout 144 MiB and not 225 MiB, about as much as in ngspice with KLU. See
  [the measurements](docs/performance.md#large-circuits). The results have the same bits.
- `ohmic run -o` writes CSV and raw files while an analysis runs, and no longer keeps its values in memory: 1,000,000 points of one signal need 13 MiB and not 29, and 200,000 points of 100 signals
  13 MiB and not 170. Only what `.meas` and `.four` read stays. The files have the same bytes. Sweeps, pipes, VCD and Touchstone still take whole tables. A raw file of a run that is killed, also by a second
  Ctrl+C, or that fills the disk says that it has 0 points. See [the guide](docs/guide/command-line.md#output).
- Equal transistors of BSIM3, BSIM4 and BSIMSOI share what follows from their card and size. One of BSIM4 takes 0.6 kB and not 3.8, and its last evaluation is smaller by a fifth.
- `ohmic run` with `.save` or `.print` needs no second copy of the columns that it writes.
- For programs in Rust: `Deck::main` is a `MainElements`, whose `iter()` gives each `MainElement`, and not a `Vec`. `SourceFile::text` is an `Arc<str>` and not a `String`.
  In a syntax tree, `Arg::Group` holds a `Box`, `Arg::Assign` a `Box` with the name, and `Statement::Element` an `Arc`. `Arg::first_word` finds the word that an argument begins with.
- Transistors in Verilog-A take about half the time in time steps. Those of large models also rest while their voltages hardly change, and use several threads in large circuits, like those of BSIM.
  A counter in IHP SG13G2 takes less time than in ngspice, about a quarter of that before. `.options bypass=0` evaluates every transistor each time. See [the measurements](docs/performance.md#the-same-counter-in-ihp-sg13g2)
  and [what it changes](docs/guide/accuracy.md#transistors-at-rest).
- No transistor rests after ten iterations of a time step, which helps difficult circuits to go on.
- A model in Verilog-A that needs more than 65,536 values at a time is an error (`VA005`).
- `snload` does not read files that version 0.3.0 wrote with `snsave`, since devices compute other last digits now.
- For programs in Rust: `DeviceBatch` has `at_once` and `record_some`, for batches that evaluate slow devices side by side, and `Record` has `begin` and `end`.

### Fixed

- `ohmic characterize`: a corner such as `lib tt=ss VDD=1.08` is an error, as everything behind `lib` is a pair of sections. It left the supply as it was without a message, so the library was that of
  another corner. Write `VDD=1.08 lib tt=ss`.
- `pd_max` with `.option warn=1` counts the power in the series resistances of diodes and power MOSFETs. Without it a transistor that conducts seemed to have a fraction of its heat.
- Python: `complete` of a slice of `Circuit.live()` was true although the analysis went on. Now only the last slice is complete.
- Schematics of KiCad: the warning `W1504` came for nets with two names that KiCad connects as they are drawn: where all global names of a net meet in one place, as with `VCC` tied to
  `+3V3`, and for a second name below the sheet where a bus brings in the net. A demo of KiCad had seven of these warnings and has none now.
- Python: the package names all crates that it contains with their licences. `memchr`, `zmij`, `serde_json`, `serde_core` and `itoa` were missing.
- `.save @r1[i]`, or `v`, `p` or `q` of an element with two terminals, with `.ac`, `.noise` or `.disto` gives the warning `W0710`: the results have its value at the operating point, often 0,
  and no small signal.
- `save i(r1)` in a script measures the current, as `.save i(r1)` in the netlist does, and an element that does not exist gives a warning. It was left out without a message.
- `.tran` with `uic` starts without searching all devices for each inner node, also those in Verilog-A. A layout of 5406 cells took no step in 6 minutes before.

### Validation

- `tools/compare_openroad.py` takes larger designs through OpenROAD, `--design gcd`, `mac` or `riscv`, and compares their registers with the Verilog source, their edges with ngspice and their longest paths with OpenSTA.
  351 and 1307 cells of SKY130 and 487 of IHP agree. 5406 cells take too long. See [layout](docs/guide/layout.md#larger-designs-from-openroad) and [performance](docs/performance.md#larger-layouts).
- Slow, typical and fast transistors with temperature, supply and wires for a counter in both PDKs, and a sense amplifier extracted with KLayout and Magic, against ngspice.
- All 602 example netlists of ngspice again: the results agree with those of ngspice 47 in the same files as with version 0.3.0.

### Known limits

- In 7 of the 602 example netlists of ngspice, Ohmic is less exact than ngspice with the default options: six logic circuits in which [transistors at rest](docs/guide/accuracy.md#transistors-at-rest)
  move nodes that never switch by microvolts, and a current after a corner. In 88 ngspice is wrong or less exact, see [the page](docs/ngspice-examples.md).
- The largest layout that runs as a whole has 1307 cells. One of 5406 cells takes too long, and a cell of SKY130 takes 1.9 MB. Circuits with BSIM4 need up to 1.5 times the memory of ngspice, and 487 cells of IHP twice.
- `ohmic optimize` can end at a good result that is not the best. It has one objective, and the yield cannot be it.
- `.stb` does not know whether a circuit with delays or more than 200 unknowns is stable. Its margins hold for one path of signals.
- `.soa` judges each pulse alone, and not the body diode of a power MOSFET. There is no avalanche energy.
- `ohmic lvs` is a help while you draw, and not the check of a foundry. Nets that only the substrate or a well holds together, pieces that share only a corner and two names on one net are warnings and no
  mismatches; `--strict` refuses them. The [guide](docs/guide/lvs.md#an-independent-test) says what was not tested. Netlists of `ohmic extract` lack the areas of sources and drains, and are not for measuring delays.
- KiCad: tried with version 9.0.7, not with 10. IBIS: no `[External Model]`, coupled packages or IBIS-AMI. Liberty: no current source models, noise or variation tables.
- SOI3 and HiSIM_HV 1.2.4 are left out for their licences. SystemVerilog has no classes, constraints or UVM.
- Programs and compiled models (`d_process`, `d_cosim`, `osdi`) are not loaded. The interface for C is built from source and was not tried on Windows, and the Python package is not on PyPI.

The page on [differences from ngspice](docs/guide/differences-from-ngspice.md) lists what netlists meet in detail.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim` also carry the terms of the authors of their models; see the notice in each.

## 0.3.0

For boards, chips and RF: schematics of KiCad without an export, differential pins of IBIS files, modulated signals and load-pull with two tones, and extracted
cells of SKY130 in less time than ngspice needs. It is still an early version: check results that matter with a second simulator or a measurement. Ohmic has not
been compared with measured boards or chips.

Programs that use the crates have to change in some places, see [Changed](#changed). Files that `snsave` of 0.2.0 wrote cannot be loaded.

### Added

- Schematics of KiCad 7, 8 and 9 without an export: `ohmic run`, `check` and `sweep` take `board.kicad_sch` with its sheets, buses, simulation models, texts and the
  analyses of its workbook, and `ohmic netlist` writes the netlist. Messages name the symbol and the sheet. The page in the browser opens these files, too. See
  [the guide](docs/guide/schematics.md#kicad).
- `--add STATEMENT` adds a line such as `.tran 1u 10m` to a netlist, for `run`, `check` and `sweep`.
- `drive=off` keeps an output of an IBIS file off.
- Pairs of differential pins of IBIS files: `B1 vdd 0 p n in file=chip.ibs pair=1` is an output, an input or both, with the delay, the threshold and the resistor between the pins that the file has.
  `ohmic check chip.ibs` lists the pairs. The symbols of KiCad for them work, too. See [the guide](docs/guide/ibis.md#two-pins-as-a-pair).
- For programs in Rust: the crate `ohmic-kicad`, and `ohmic_session::schematic`. In a page, `convertSchematic` makes the netlist of a schematic.
- `.loadpull` with two tones (`f2`): the products of the third and fifth order beside them, the intercept, and the load with the least products, also with a load of its own
  at the difference of the tones (`gamma0`). Tuners from Touchstone files, for the harmonics (`tuner`) or as measured positions (`files`). See
  [the guide](docs/guide/analyses.md#two-tones).
- Transmission lines and models with `absdelay` in `.pss`, `.pnoise` and `.hb` with `osc`, by harmonic balance, and in `.pnoise` with two tones. The noise of lossy lines counts.
- `.pnoise` with `harmonics` and one tone finds the steady state by harmonic balance, also for oscillators.
- `.pac` and `.pxf` find small signals around a steady state by harmonic balance: the gain of a mixer over the frequency, and how much of every source, such as a supply, reaches an output.
  See [the guide](docs/guide/analyses.md#small-signals-around-a-steady-state).
- `.env` follows the envelopes of modulated signals by harmonic balance, without a step for each period of the carrier: the envelope of each harmonic, the spectrum
  around the carrier, the power in the neighbouring channels and the error of the symbols. See [the guide](docs/guide/analyses.md#modulated-signals).
- The source `vmrf` makes a carrier with BPSK or QPSK and the usual filters, in every analysis over time. See [the guide](docs/guide/netlist.md#digital-modulation).
- `.cell` of `ohmic characterize` has `footprint=`, and tie cells, which have no inputs, can be characterized.
- `tools/compare_openroad.py` takes a counter through OpenROAD and compares wires, delays and power. See [layout](docs/guide/layout.md#a-file-from-openrcx) and
  [cells](docs/guide/characterization.md#in-openroad).
- Circuits with 200 or more transistors of BSIM or HiSIM at work evaluate them on several threads, as many as `--jobs` says or
  `ohmic_session::set_threads`. Results have the same bits for any number of threads.
- `.options bypass` leaves out transistors of BSIM3, BSIM4 and BSIMSOI at rest in transient analyses of circuits with 64 or more. It is on; `bypass=0` turns it
  off. It had no effect before. See [the guide](docs/guide/accuracy.md#transistors-at-rest).

### Changed

- A voltage or current source with the word `DC` twice, as KiCad writes `DC dc 0`, runs. Messages explain other lines that KiCad exports wrongly.
- MOSFETs of level 7 are BSIM3 in the dialect `pspice`.
- In a page, a member of a request to the WebAssembly module that does not exist, such as `limit` for `limits`, is an error. It was ignored.
- For programs in Rust: `Steady` of shooting has the field `is_examined`, which tells whether its multipliers are known.
- For programs in Rust: `AnalysisSpec` has the cases `Envelope`, `PeriodicAc` and `PeriodicTransfer`, `Waveform` the case `Modulated`, `PeriodicFailure` the cases `SignalTooFast` and `NoSmallSignal`, and `EvalContext` the field `slow_time`.
- For programs in Rust: `Component` of `ohmic-ibis` has pairs of the type `Pair` and the field `joints`, `Model` the fields `resistance` and `difference`, `Buffers` the field `twin`, and `Nodes` the field `is_pair`.
- For programs in Rust: `PullRequest` has `places` in place of `chart`, `first` and `second`, and its new field `second` is the second tone.
- For programs in Rust: `nets` of `ohmic-kicad` returns `Connections`, which have the nets and the warnings.
- For programs in Rust: `Options::max_order` is 1 or 2, `Options::HIGHEST_ORDER`.
- For programs in Rust: `SimWarning` has the cases `CoarseEnvelope` and `BesidePort`.
- Energies in Liberty files that depend on the state have no table for any state beside them. OpenSTA added it, which gave a flip-flop at rest with a running clock more than twice its power.
- `ohmic compare-lib` compares a table for both directions, for any state or for a state that the new file divides with what the tables of single states give.
- Large circuits need less time and memory, see [the measurements](docs/performance.md#large-circuits). Files that `snsave` wrote before are of another version, and `snload` says so.
- For programs in Rust: `ohmic_engine::run` takes `&Circuit`. `Session::deck` is no longer `const`, because points share the netlist until one changes it.
  `ElementKind::VoltageSource` and `CurrentSource` hold a `Box`. A `DeviceModel` that takes long can be evaluated on several threads: `is_slow`, `record` and `can_rest`.
- For programs in Rust: a circuit made from a netlist without an analysis of noise may lack parts that only noise needs. `Options::with_noise` says so to devices, `DeviceModel::lacks_noise` and
  `DeviceBatch::lacks_noise` to the engine, which then refuses such an analysis. `AnalysisSpec::has_noise` tells which ones these are.
  `Changes::with_noise` asks for these parts without such an analysis.

### Fixed

- A transient analysis no longer tries the same time step for ever where corners of lines or of digital signals meet but for rounding.
- `maxord` above 2 with `method=gear` counts as 2, with a warning. With the higher orders, circuits with little damping grew without limit, or ended with a time step that was too small.
- `.env` warns when `env_step` is too long for the signal. Before, a carrier modulated by a sine of 1 MHz had nearly no power with a step of 2 us, without a word.
- `.loadpull` warns when another source has a frequency of the source port. Its power counted as gain.
- Schematics of KiCad get a warning about each net with two names that KiCad may connect in another way across sheets, also with `ohmic netlist --nets`.
- In schematics of KiCad, two buses without labels at pins of the same name, such as those of a sheet that is used twice, were one bus. They are apart, as in KiCad.
- `.loadpull` warns of current sources and ports whose direct current gives power that `pdc`, `efficiency` and `pae` leave out.
- `.four` and `fourier` warn if a period has too few time points for the harmonics, or a waveform bends between two that are too far apart. Ten points of a pure sine gave a distortion of 1.2 % without a word.
- Several rules in `connectrules` that fit the same place and say different things give a warning.
- `$bound_step` in Verilog-A with a step far too short for the analysis is an error. It was one only for 0 and less.
- An error in one element no longer gives further errors about the couplings of its coils.
- The delays of an exclusive or for any state have a table for each direction in Liberty files. With one for both, OpenSTA gave edges the delay of the slower direction.
- `default_fanout_load` of Liberty files is 1. OpenSTA warned about 0.
- `.parasitics` no longer reports every supply pin when the test bench ties an input of the block to the supply or the supply is a `.global` node, nor transistors and instances outside of `instance`.
- BSIM4 with `tnoimod=1`, as in SKY130, has the two nodes for its noise only in netlists with an analysis of noise. With them many transient analyses ran with twice the digits: a counter of 72 cells now takes a fourteenth of
  the time, see [the measurements](docs/performance.md#a-counter-in-sky130).

### Known limits

- In 7 of the 602 example netlists of ngspice, Ohmic is less exact than ngspice with the default options: six logic circuits in which [transistors at rest](docs/guide/accuracy.md#transistors-at-rest)
  move nodes that never switch by microvolts, and a current after a corner. In 88 ngspice is wrong or less exact, see [the page](docs/ngspice-examples.md).
- Circuits of IHP SG13G2, whose transistors are in Verilog-A, take longer than in ngspice: 1.6 times in a counter of 72 cells. So does a transient analysis of SKY130 in a netlist that also has `.noise`.
- Large circuits need 1.3 to 1.6 times the memory of ngspice.
- KiCad: tried with version 9.0.7, not with 10. The warning about nets with two names can come needlessly.
- IBIS: no `[External Model]`, coupled packages or IBIS-AMI. Liberty: no current source models, noise or variation tables. The largest layout that was tried has 75 cells.
- `.env` knows BPSK and QPSK, and takes no transmission lines, noise or oscillators.
- SOI3 and HiSIM_HV 1.2.4 are left out for their licences. SystemVerilog has no classes, constraints or UVM.
- Programs and compiled models (`d_process`, `d_cosim`, `osdi`) are not loaded. There is no interface for C, and the Python package is not on PyPI.

The page on [differences from ngspice](docs/guide/differences-from-ngspice.md) lists what netlists meet in detail.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim` also carry the terms of the authors of their models; see the notice in each.

## 0.2.0

For boards and chips: limits with corners and yield, drawings of Xschem and KiCad, the pins of chips from IBIS files, the parasitics of a layout, and Liberty files of
logic cells. It is still an early version: check results that matter with a second simulator or a measurement. Ohmic has not been compared with measured boards or
chips.

Programs that use the crates have to change in some places, see [Changed](#changed).

### Added

- Pins of digital chips from IBIS files: `B1 vdd 0 out in file=chip.ibs pin=2` with the package, the corners and the waveforms of the file, for inputs, outputs,
  three-state and open-drain buffers. `ohmic check chip.ibs` lists what a file has. See [the guide](docs/guide/ibis.md) and the
  [lesson](docs/tutorial/board-signals.md).
- `.parasitics file [instance=name] [corner=min|typ|max]` lays the resistors and capacitors of a layout from a DSPF or SPEF file on the nets of a netlist, and
  reports every net and pin that does not fit. See [the guide](docs/guide/layout.md).
- `.option rcfreq=f` with `rcerror=e` takes resistors and capacitors out of the circuit that change the admittance of its wires by at most `e` up to the
  frequency `f`. `ohmic run` says how many. `Deck::reduction` has the same for programs.
- Netlists that Xschem writes run as they are, and many of KiCad, see [the guide](docs/guide/schematics.md): parameters of an instance that read each other, `.save`, `.print` and
  `.plot` in subcircuits, `/gnd` and names of nets of KiCad, and messages that say what to change in the drawing.
- `.option savecurrents`, and raw files with the names that ngspice gives to elements in subcircuits, so that Xschem shows them in the drawing.
- The dialect `ngspice-hs`, which is `set ngbehavior=hsa` of ngspice.
- `.spiceinit` beside the netlist sets `sourcepath` and names compiled models, whose Verilog-A source is read. `--spiceinit FILE` names another file.
- `$NAME` and `${NAME}` in file names stand for variables of the environment, in the command line program.
- For programs in Rust: `LoadContext` has the fields `folders`, `models_at_hand` and `variable`, and `Dialect` the case `NgspiceHs`.
- `ohmic verify` for specification files: limits for measurements over corners, temperatures and other values, and the yield of random circuits with its confidence
  interval, see [the guide](docs/guide/specifications.md). It writes text, JSON, CSV and JUnit, and has exit code 3 for a missed limit. The same in Rust as
  `ohmic_session::verify` and in Python as `ohmic.verify`.
- `ohmic characterize` simulates logic cells and writes a Liberty file with their delays, slopes, energies, capacitances, leakage, setup, hold, recovery and removal times
  and shortest pulses. `ohmic compare-lib` compares two such files table by table. See [the guide](docs/guide/characterization.md). The same in Rust is the crate `ohmic-liberty`.
- `Variation::sections` and `Variation::sample` for programs in Rust: other sections of the libraries, and random circuits, as points of a sweep.
- Devices from their doping have two dimensions: diodes and bipolar transistors with `numd` and `nbjt` of level 2, and MOSFETs with `numos`, in the format of
  CIDER. They have electrodes, insulators with a charge at their surface, recombination at surfaces, and the mobility of an inversion layer, in every
  analysis but noise. See [the guide](docs/guide/netlist.md#devices-in-two-dimensions).
- The [manual of ngspice, item by item](docs/ngspice-manual.md): what Ohmic does with each element, statement, command, variable and code model, checked by
  small netlists in both programs.
- Scripts: `stop`, `resume`, `step`, `status` and `delete` for transient analyses; `spec`, `diff`, `alias`, `begin`, `strstr`, `strslice`, `shift`,
  `wrnodev`, `linearize np=`, the forms of `alter` and `altermod` without equal signs, and the variables `noclobber`, `sourcepath`, `measureprec`, `nosort` and
  `rawfile`.
- `i(r1)` for the current of any element with two terminals, and `.probe` for the current into every terminal of elements and subcircuits, voltages and powers.
- Scripts: `show`, `showmod`, `devhelp`, `inventory` and `trace`.
- Scripts: `snsave` and `snload`, to go on with a transient analysis in another process with the same results, bit by bit.
- The options `autostop`, `interp`, `xmu` and `ramptime`.
- `.option warn=1` reports devices that leave their ratings, such as `vds_max`, `ic_max` and `pd_max`, and `maxwarns` how often.
- Noise of resistors whose value is an expression, with `noisy=1` or `set enable_noisy_r`; `set notrnoise`.
- `pre_set auto_bridge_...`, `auto_bridge_parm_d` and `family` choose the bridges between digital and analog nodes, and `digital_delay_type` the kind of
  delays. `B`, `E` and `G` can read digital nodes of `A` elements.
- Scripts: `rusage`, `deftype v`, `specwindow=gaussian` with `specwindoworder`, `wr_onespace` and `measoutfile`; the options `acct` and `seedinfo` for
  `ohmic run`. `display` names every type that `settype` gave.
- `altermod mod file=name`, and functions of `.func` in `par('...')` and `param=` of `.meas`.
- Diodes that heat themselves, with a third node and `thermal`.
- Inductors from the turns and the size of the coil in their model; `m`, `scale`, `temp`, `dtemp` and `ac` in models of R, L and C; `x\y`, a division
  without a rest; and `E` and `G` with `table=(...)`.
- `par('...')` in `.meas`, and with a name in `.print`, `.plot`, `.save` and `.four`.
- The options `rshunt`, `cshunt`, `rseries`, `defl`, `defw`, `defad` and `defas`. They had no effect before.
- The language for test benches in SystemVerilog, see [the guide](docs/guide/systemverilog.md#test-benches):
  - Immediate assertions, `$info`, `$warning`, `$error` and `$fatal`. A failed test gives exit code 1, and entries of `warnings` in JSON have a `severity`.
  - `string` with its methods, `$sformatf` and `$sformat`; dynamic arrays, queues and associative arrays with their methods.
  - `join_any`, `join_none`, `wait fork` and `disable fork`; `mailbox`, `semaphore` and `process`; `$urandom_range`.
  - `clocking` blocks, `##n`, and `program`.
  - `assert`, `assume` and `cover property` with sequences, `|->` and `|=>`, `disable iff`, `$past`, `$rose`, `$fell` and `$stable`.
  - Functions without a result can call themselves, and an unpacked array can be a port of a module in the netlist.
- Modules inside modules in Verilog-A, with parameters and ports by name or by order, `defparam`, and up to 50 levels, see
  [the guide](docs/guide/verilog-a.md#modules-inside-modules). They work in all analyses, and `.step`, `.sens` and `alter` reach their parameters through the
  module around them.
- `.pss`, `.hb` and `.pnoise` for elements of a `.vams` file with modules inside modules, if nothing in them is digital.
- For programs in Rust: `Layout::set_size` says how large an unknown and its equation usually are, for devices whose unknown is a charge or a temperature. All
  tolerances follow, see [the guide](docs/library/devices.md#other-unknowns).
- MOSFETs of level 68: HiSIM2 2.8.0 of Hiroshima University and STARC, with bins, a doped channel, non-quasi-static charges, gate and substrate
  networks and noise, in the new crate `ohmic-hisim`.
- MOSFETs of level 73: HiSIM_HV 2.2.0 of the same authors, for high voltages, with the drift region, self-heating, and nodes for the substrate and the
  temperature. Version 1.2.4 is left out for its terms.
- `$info`, `$warning`, `$error` and `$fatal` in the digital half of a `.vams` file, as in SystemVerilog.
- Modules without ports, such as test benches, can stand in a netlist: `N1 testbench`.
- Models of the timer 555, in Verilog-A and with a digital latch in Verilog-AMS, and of the op-amp 741, with netlists and a test bench in `examples`. Two
  lessons build them, and the front page has them with knobs, formulas beside the simulated values.
- Random numbers in analog code: `$rdist_normal` and its relatives, `$dist_normal` and so on, `$random` and `$arandom`, see
  [the guide](docs/guide/verilog-a.md#random-numbers). The editor completes and explains them.
- A SAR converter with 10 bits in Verilog-AMS, `examples/sar_adc_10b.cir`: random errors of its weights, a switch that leaks, a bench that checks each code,
  and a program in Python for DNL, INL and effective bits. A lesson measures them, and the front page has it with knobs.
- A PLL with a charge pump in Verilog-AMS, `examples/pll_cp_intn.cir`, that makes 100 MHz from 10 MHz. Its bench fails if the loop does not lock. Tests compare
  damping, overshoot, time to lock and the limit of stability with theory. A lesson builds it from its blocks, and the front page has it with knobs.
- A buck converter with a digital PID controller in Verilog-AMS, `examples/buck_sync_digital.cir`, with a bench for load steps, ripple, dead time and body
  diodes. `buck_averaged.cir` has its loop for `.ac`, `buck_loop.cir` measures it, and `buck_fast.cir` runs without a clock. Tests compare ripple, duty cycle, losses and phase margin
  with theory. A lesson builds it, and the front page has it with knobs.
- Digital code of a `.vams` file reads voltages inside other modules, such as `V(dut.n_sw)`.
- For programs in Rust and Python: circuits that run step by step beside another program. A source written with `external` follows the times and values of
  `Session::drive`, with a resistance that `Session::set_resistance` changes, `Pauses::until` ends a slice at a time, and `Session::value` reads a voltage there. In Python all of this is
  `Circuit.live`. See the guides for [Rust](docs/library/running.md#step-by-step-beside-another-program) and
  [Python](docs/library/python.md#step-by-step-beside-your-program).

### Changed

- `set ngbehavior=hs` and `hsa` choose the dialect `ngspice-hs`. They chose `hspice` before.
- In the ngspice dialects, a parameter that a subcircuit does not have, `ibv=0` of a diode, a seventh value of `SIN`, and parameters of JFET and resistor cards that
  ngspice ignores no longer stop the netlist; all but `ibv=0` give a warning.
- `$error` in Verilog-A no longer ends the analysis. The run fails with exit code 1, as after an `$error` in SystemVerilog.
- Scripts and Verilog modules write files only in the folder of their netlist and those inside it. `--allow-write` of `ohmic run` and `ohmic sweep` allows
  every place, as before. In `ohmic-control`, `Permissions` has `writes` in place of `protected`.
- A `.print` or `.plot` without results or without the name of an analysis is left out with a warning, as in ngspice, and is no longer an error.
- In parameters `x**y`, `x^y` and `pwr(x,y)` are powers of the size of `x`, as in ngspice: `{(-2)**3}` is 8. So they are in the parameters of `.meas`.
- The dates of results of scripts say that they are in UTC.
- Variables that change results in ngspice and nothing here give a warning in scripts.
- For programs in Rust: `Pauses::until` is a time at which a transient analysis takes a point and pauses. `Pauses::after_step` is optional and returns `AfterStep` in
  place of `bool`, and `Pauses::default()` never pauses.
- For programs in Rust: a failure of a periodic steady state, its noise or load-pull is `SimError::Periodic` with a `PeriodicFailure`, an enum with a case
  for each reason. It was `SimError::Request` with a text. Code that looked for words in that text matches on the case now. The solvers of
  `ohmic-rf` name no statements of a netlist any more; messages for netlists are as before.
- For programs in Rust: `SimWarning::Failure`, `RemarkKind::Failure` and `Notice::Failure` are new, and so are cases to handle in a `match`.
- For programs in Rust: `UnknownInfo` has a field `size`, and `UnknownInfo::new` makes one of the usual size. It and `Topology` are no longer `Eq`. A type that
  implements `Layout` needs `set_size`. `Tolerances::of_unknown` and `of_equation` of `ohmic-rf` take the `UnknownInfo` in place of its kind.
- Digital modules save less at each step, only what has changed of the events that are planned.

### Fixed

- On the front page, traces in a part of the screen named too small a value for each division.
- `@(cross(...))`, `@(above(...))` and `last_crossing` lost pairs of crossings, without a message, if a time step was longer than half a period of an oscillator such as
  `sin(6.28 * idtmod(f, 0, 1))`, or if a peak passed the level between two points. The time step now
  [follows what goes round](docs/guide/verilog-a.md#oscillators-and-the-time-step), and ends at such a peak.
- After a pause of a transient analysis between two corners, a corner that a source has since then, or a new `stop when time = ...`, was stepped over.
- After each pause of a transient analysis, warnings that it had given before came again.
- At an operating point, two `@(above(...))` in digital code of a `.vams` file that set the same variable one after the other left the value of the one that stands
  last in the text. Now the last event counts. An oscillator could so rest in a state that does not exist, without an error.
- `@n1[q]` showed the initial value of a variable that a model sets in some cases only and never reads. There is a warning now, or no such quantity if the variable keeps its value.
- In a `.dc` sweep, `@(above(...))` in digital code of a `.vams` file also acted at points where only an earlier one had the event.
- The schematic editor asked for a ground when a circuit was only a test bench without pins.
- `.print` and `.save` did not know the internal nodes of an element, such as `v(n1#mid)`, although the results have them.
- A variable of a Verilog-A model that `@(initial_step)` and ordinary statements set forgot its value from point to point, against the guide. It keeps it
  now. A variable that no event sets still begins anew at each point, and there is a warning if that changes a result, see
  [the guide](docs/guide/verilog-a.md#variables-with-a-memory).
- A transient analysis could stop with "time step too small" when a large gain made the last digit of a voltage larger than `abstol` allows, as in some
  models of operational amplifiers.
- `.hb` did not converge for circuits with several integrals of Verilog-A models, `idt`, because of rounding errors.
- `%m` in a text of a module inside others in a `.vams` file left out the names of the inner instances.
- The first example of the simulator, when it arrived late, led away from a part of the page that somebody had chosen on a phone.
- `force` or a procedural `assign` in Verilog whose value depends on itself, as in `assign n = n + 1;`, is an error. It let the program hang.
- A Verilog task that disables itself ends all its calls, not only its own.
- A call or a `disable` of a variable in a named block, such as `block.i;`, is an error. It let the program hang.
- `%08.3f` fills a real number with zeros, not with spaces.
- A node that only capacitors of 0 F reach, as Magic writes them for `0.00fF`, stays at 0 V with a warning. The circuit had no unique solution before.
- A second `.option scale` with another value gives a warning: the last one holds for the whole circuit, in a netlist from a layout as in the models.

### Known limits

- SOI3 and HiSIM_HV 1.2.4 are left out for their licences.
- The readers of DSPF, SPEF and IBIS files were tried with files of our own and, for IBIS, 17 published ones, but with none of OpenRCX or a commercial extractor. No Liberty
  file was read by OpenROAD.
- KiCad: of the 18 demonstrations for simulation that KiCad 9.0.7 exports, 6 run as they are. Most others name no analysis or no output, and some stop at statements that Ohmic
  does not read yet, such as `temp` in an expression. This is the next step of the [plan](docs/plan.md#kicad-and-ibis).
- IBIS: no differential pins, `[External Model]`, coupled packages or IBIS-AMI. Liberty: no current source models, noise or variation tables.
- `cross` can still miss crossings near the very top of a wave or of products of oscillators, see [the guide](docs/guide/verilog-a.md#oscillators-and-the-time-step).
- SystemVerilog has no classes, constraints or UVM.
- Circuits with 100 000 parts need more memory than in ngspice, 347 MB beside 140 MB in our example.
- Programs and compiled models (`d_process`, `d_cosim`, `osdi`) are not loaded. There is no interface for C, and the Python package is not on PyPI.

The page on [differences from ngspice](docs/guide/differences-from-ngspice.md) lists what netlists meet in detail.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim` also carry the terms of the authors of their models; see the notice in each.

## 0.1.0

The first version. It is an early one: check results that matter with a second simulator or a measurement. Ohmic has not been compared with
measured boards or chips.

### What it does

- Reads SPICE netlists with subcircuits, parameters, expressions and libraries, also in the dialects of HSPICE, PSpice and LTspice where it has what
  they ask for.
- Analyses: `.op`, `.dc`, `.tran`, `.ac`, `.noise`, `.tf`, `.sens`, `.pz`, `.disto`, `.sp`, periodic steady states with `.pss` and `.hb`, their
  noise with `.pnoise`, and load-pull.
- Measurements, `.control` scripts, sweeps and Monte Carlo on several cores.
- Transistors and diodes: Gummel-Poon, VBIC, HICUM Level 2, JFETs, MESFETs, HFETs, IGBTs, power MOSFETs, MOSFET levels 1 to 3, 6 and 9, BSIM1 to
  BSIM4, BSIMSOI, and diodes and bipolar transistors from their doping in one dimension.
- Models in Verilog-A, compiled from their source, such as PSP103, BSIM-BULK, BSIM-CMG and MEXTRAM. The PDKs SKY130, GF180MCU and IHP SG13G2 load.
- Digital parts: code models in the manner of XSPICE and PSpice, modules in Verilog, digital SystemVerilog, and Verilog-AMS.
- A program with a terminal interface and an HTTP server, Rust crates, a Python package that is built from source, and a simulator in the browser.
- Compared with ngspice 47 on the 602 files of its examples and tests: 368 run in Ohmic and 358 in ngspice. Of the 379 whose results can be
  compared, 234 agree within 1 %. The [page about them](docs/ngspice-examples.md) gives the cause of every other difference.
- Pure Rust: no C, C++ or Fortran compiler is needed. Rust 1.88 or later.

### Known limits

- HiSIM2 and HiSIM_HV are missing. SOI3 is left out for its licence.
- Device simulation from the doping has one dimension only: no `numos`, and no `numd` or `nbjt` of level 2.
- SystemVerilog has no classes, constraints, assertions or UVM.
- Scripts lack some commands of ngspice, such as `stop` and `resume`. Programs and compiled models (`d_process`, `d_cosim`, `osdi`) are not loaded.
- No checks of a layout, and no extraction of parasitics.
- Large circuits were not a goal of this version. ngspice can be faster for them.
- Scripts and netlists can write files wherever the user may. Do not run those of strangers on the command line; the server and the
  browser do not let them.
- There is no interface for C, and the Python package is not on PyPI.

The page on [differences from ngspice](docs/guide/differences-from-ngspice.md) lists what netlists meet in detail.

### Licences

MIT or Apache-2.0. The crates `ohmic-bsim` and `ohmic-hicum` also carry the terms of the authors of their models; see the notice in each.
