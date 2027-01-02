# Getting started

The [simulator on the web page](https://cyberdynecorp.github.io/ohmic/#/simulator) needs no installation. For the program `ohmic` you need
[Rust](https://www.rust-lang.org/tools/install) 1.88 or later. There are no finished programs to download. This fetches the source from
[crates.io](https://crates.io/crates/ohmic), then builds and installs the program, which takes some minutes:

```sh
cargo install --locked ohmic
```

The same command brings a newer version later. For changes that no version has yet, and for the examples, take the repository:

```sh
git clone https://github.com/CyberdyneCorp/ohmic
cd ohmic
cargo install --locked --path crates/ohmic-cli
```

Save this as `filter.cir`:

```spice deck
My first filter
.param r=1k c=1u

Vin in  0   pulse(0 1 0 1n 1n 1 2)
R1  in  out {r}
C1  out 0   {c}

.tran 10u 5m 0 10u
.meas tran half when v(out)=0.5
.end
```
<!-- saved as filter.cir -->

The first line is always the title. Every other line is an element, a statement that starts with
a dot, or a comment that starts with `*`. Node `0` is ground.

**Check** it without simulating:

```text
ohmic check filter.cir
```

**Run** it:

```text
ohmic run filter.cir
```

This prints the range of every voltage and current, and the measurement: the output passes half
the step after `r * c * ln(2)`, which is 693 us<!-- = half -->.

**Keep the waveforms** in a file for a spreadsheet, or look at them in the terminal:

```text
ohmic run filter.cir -o filter.csv
ohmic tui filter.cir
```

**Vary** a value:

```text
ohmic run filter.cir --param r=2k
ohmic sweep filter.cir --param r=1k:5k:1k
```

When something is wrong, the message points at the place:

```text
error[E0202]: `1k5` is neither a number nor a parameter
 --> filter.cir:5:13
  |
5 | R1  in  out 1k5
  |             ^^^
  = help: write `1.5k`; a letter cannot stand for the decimal point
```
