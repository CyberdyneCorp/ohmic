# Buffers from IBIS files

The makers of digital chips describe the pins of these with tables of currents and waveforms, in the text format IBIS. This crate reads such files.
It was written from the public specification *I/O Buffer Information Specification*, version 7.2, of the IBIS Open Forum (ibis.org), without a look at the
source of `ibischk`, `s2ibis` or a simulator.

## The reader

`read` goes over the text once, line by line and without recursion. A file is untrusted:

- Memory grows in proportion to the text. A table has at most 10 000 rows (the standard allows 100 and 1000), a model at most 100 waveforms.
- After 20 errors reading stops, and at most 200 warnings are kept.
- An error with the code `E1402` concerns one model or component, and the others can be used. After any other error the file is not used.

| Keyword | What happens |
| --- | --- |
| Known and used | Its data are in `File`. A subparameter that the standard does not have gives a warning |
| Known and not used, `keywords.rs` | It is noted in `left_out` of its model, component or file, with what is missing without it |
| About tests, limits and people, such as `Vmeas` or `[Notes]` | Nothing, since they change no result |
| Not in the standard | A warning |

`[Initial Delay]` needs nothing: it tells tools with one waveform at a time which part of a table is a delay. Here each edge keeps its own time.

The checks of `check.rs` are those that the standard names (what each type of model needs, names that exist, first and last rows without `NA`), and three about data
that are allowed but wrong for a simulation: the current of a half and the clamps together must not fall while the voltage rises, tables of the pull-up have to count
their voltage from the supply, and currents into the pin are positive.

A keyword is noted in `left_out`, and `LeftOut::warning` tells it. `ohmic check` does so for the whole file, a netlist for the models and pins that it uses.

## The buffers

`Behaviour` is a model in one corner, `Buffers` a batch of elements with the same one. A buffer is a device like any other: it reports the
current into its nodes, its charge and their derivatives, and the engine integrates. [The guide](../../docs/guide/ibis.md) has the nodes and parameters.

The current into the die is `Ku I_pu + Kd I_pd + I_clamps + C_comp dV/dt`. At the die, the package follows as a node and a branch of its own.

- **Tables** (`curve.rs`, `waveform.rs`) are monotone cubic curves after Fritsch, Carlson and Butland (1980, 1984). Corners of straight lines would
  force small steps, and other cubic curves overshoot.
- **Shares** (`edges.rs`). At a waveform with the load `R` to `V`, the current of the die is known at each moment: `(V - v)/R` less those of the clamps
  and the capacitances. Two waveforms give `Ku` and `Kd`, more give them by least squares (Muranyi, IBIS Summit of 9 February 2006; Ross, DesignCon IBIS
  Summit of 30 January 2015). With one, `Kd = 1 - Ku`. Where the equations leave something open, the shares
  add up to 1, and after that they stay near those of the moment before.
- **Energy.** A share below zero is a negative resistance. The capacitance of the die holds it, but nothing does at a rail with an inductance, so with
  rails of the circuit and without `C_comp` the least share is zero, and the other half does alone what it can.
- **Clamps** keep their last current on the side where they block. The standard gives the clamp to the supply only the range above the supply
  (section 9 of the specification), and a line that goes on from there would load the signal.
- **Ends.** The tables and the end of a waveform differ a little. The first half that moves carries this difference at the start of the edge, and
  the last one at its end, so the shares are exactly 0 and 1 at rest and nothing jumps.
- **Time** (`shapes.rs`, `switching.rs`). A half remembers when its edge began. It asks the engine for steps in which a share changes by at most 4 %, and
  for a point at each beginning. An input that crosses a threshold ends the step near that moment.
- **Early edges** take over after their own delay, from the share that there is, with their shape made smaller to fit. Adding the shapes of both edges was tried first, but
  outputs whose falling edge is slower than the rising one then came to rest beside the rails.

## Pairs

`pair.rs` has the rows of `[Diff Pin]` and `[Series Pin Mapping]`. In a batch a pair is two devices that share their input. The second one inverts and has its own package, and the one that comes later has a
delay, which moves the start of its edges. So everything above holds for each side.

- The first device tells the level. Its ground is the die of the second one, and its thresholds are plus and minus `vdiff`. The least is 1 mV, so that rounding errors do not switch it.
- A resistor between the pins connects the dies.
- Two tables do not know the voltage at the other pin. A model with a surface over both voltages could, but the format has none for a half that switches, only for a series element that is always the same.
  The IBIS Modeling Cookbook 4.0, section 4.6, takes such an element out of the measured currents. Ohmic uses only its resistor.

## Proof

`crates/ohmic-session/tests/buffers.rs` has the proof with `examples/ibis/io_cell.ibs`, and `pairs.rs` and `pair_proof.rs` that for pairs.
