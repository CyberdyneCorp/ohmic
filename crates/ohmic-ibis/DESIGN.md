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
