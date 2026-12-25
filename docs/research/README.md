# Source audits

Read on 2026-12-25 to plan this project. They are records, not specifications. `<ref>` is a
folder holding the clones and `<audit>` is a scratch folder that was not kept.

| Source | Commit |
| --- | --- |
| [RustSpice](https://github.com/lab-emi/RustSpice) | `c4bbb8b` |
| [ngspice](https://github.com/imr/ngspice) (mirror) | `69fd6d4` |
| [Termite](https://github.com/vanedaltro/termite) | `5e58a69` |

An independent pass checked 79 findings. These corrections override the reports:

- **Cards after `.end`:** ngspice simulates them too. This is not a RustSpice defect.
- **`.param` in a false `.if`:** ngspice also applies it. We must choose between compatibility and scoping.
- **`{temper}` in a source value:** ngspice rejects it. The real RustSpice gap is `temper` in B sources.
- **`.step` with `.tran`:** RustSpice fails only when no source sets a frequency. It never outputs the stepped waveforms.
- **JFET temperature in RustSpice:** scaling is missing, but shows only when temperature coefficients are given.
- **Pole-zero in ngspice:** only the `T` line is reliably rejected. A TXL line is silently left out.
- **Termite tooltips:** only values from about 1e-3 to 5e-3 print as 0.
- **GPL files in ngspice:** `COPYING` omits `src/xspice/verilog/vpi.c` and `src/xspice/vhdl/ghdl_vpi.c`.

The architecture report is a proposal. Where it differs from [the plan](../plan.md), the plan wins.
