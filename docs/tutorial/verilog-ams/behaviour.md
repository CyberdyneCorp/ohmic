# Sources, noise and behaviour

A model need not describe a part of silicon. It can also describe what a block *does*, long before anybody knows its
transistors. After this lesson you can write such a block, an amplifier with a gain, a bandwidth, limits and noise, and
build larger blocks from it.

## An amplifier

```verilog file=amplifier.va
`include "constants.vams"
`include "disciplines.vams"

module amplifier(in, out);
    input in;
    output out;
    electrical in, out;
    parameter real gain   = 10;
    parameter real pole   = 100k from (0:inf);  // Bandwidth, Hz
    parameter real limit  = 5    from (0:inf);  // Highest output, V
    parameter real en     = 10n  from [0:inf);  // Noise at the input, V per root hertz
    parameter real corner = 1k   from [0:inf);  // Where flicker noise equals white noise, Hz
    real x;

    analog begin
        x = laplace_nd(gain * V(in), {1}, {1, 1 / (2 * `M_PI * pole)});
        V(out) <+ limit * tanh(x / limit);
        V(out) <+ white_noise(pow(gain * en, 2), "white");
        V(out) <+ flicker_noise(pow(gain * en, 2) * corner, 1, "flicker");
    end
endmodule
```

- `V(in)` with one node is the voltage against ground.
- `V(out) <+ ...` makes the output a **voltage source**. Until now every contribution was a current. One module can do
  both, at different branches.
- `laplace_nd(x, {1}, {1, a})` is a **filter**. The two lists are the coefficients of a fraction in the variable s,
  which stands for j · 2π · frequency, from the constant upwards: here 1 / (1 + a s), a low-pass filter with the corner 1 / (2π a).
- `limit * tanh(x / limit)` is a straight line for small `x` and flat at ±`limit`.
- **Noise** is a small random voltage. [Lesson 12](../noise-and-distortion.md) of Learn SPICE shows how `.noise` computes
  it. `white_noise(p)` adds noise whose power `p`, in V² per hertz, is the same at all frequencies. The power of
  `flicker_noise(p, 1)` is `p` at 1 Hz and falls with 1/f. The text is a name for listings.

All three analyses of small and large signals use this one text:

```spice deck
An amplifier in a few lines
.hdl "amplifier.va"
.model amp amplifier gain=10 pole=100k limit=5
V1 in  0   dc 0 ac 1 sin(0 0.2 1k)
N1 in  out amp
R1 out 0   10k
.ac dec 20 10 10meg
.noise v(out) V1 dec 20 1 1meg
.tran 2u 2m 0 2u
.meas ac    low     find vm(out) at=100
.meas ac    bandwidth when vm(out)=7.0711
.meas noise at10    find onoise_spectrum at=10
.meas noise at1k    find onoise_spectrum at=1k
.meas noise at1meg  find onoise_spectrum at=1meg
.meas tran  top     max v(out)
.print ac v(out)
.print noise onoise_spectrum
.print tran v(in) v(out)
.end
```

<!-- slide Gain: .model amp amplifier gain=[2 to 50] pole=? limit=? -->
<!-- slide Limit in V: .model amp amplifier gain=? pole=? limit=[1 to 10] -->

## What to look at

**`.ac`.** The gain is 10.00<!-- = low -->, and falls to 1/√2 of it at 100.0 kHz<!-- = bandwidth -->, as `pole` says.

**`.noise`.** At high frequencies only the white part is left: 10 nV at the input times the gain is 100 nV per root
hertz, and the simulation has 100.0 nV<!-- = at1meg --> at 1 MHz. At 1 kHz both parts have the same power, so the
density is √2 times that, 141.4 nV<!-- = at1k -->. At 10 Hz the flicker noise has a hundred times the power of the
white: 100 nV · √101 = 1005 nV, simulated 1.005 uV<!-- = at10 -->.

**`.tran`.** A sine of 0.2 V should give 2 V. It gives 1.90 V<!-- = top -->, as `tanh` bends early: 5 · tanh(0.4) =
1.90.

The module never mentions an analysis. For `.ac` the simulator takes the slope of `tanh` at the operating point, for
`.tran` it turns the filter into a differential equation, and noise acts only where it is asked for.

## Is the noise filtered?

Look at the order of the lines. The filter acts on `V(in)`, and the noise is added behind it. So the noise of this
amplifier does *not* fall above 100 kHz. In most real amplifiers it does. To change that, add the noise to an internal
node `a` with `V(a) <+ V(in) + white_noise(en * en);`, and let the filter begin there with `gain * V(a)`. A model says
exactly what is written, and only you know whether you meant it.

## Try it

- Raise the input to `sin(0 2 1k)`. The output becomes flat at 5 V, while `.ac` shows nothing of it.
  <!-- try: with V1 in 0 dc 0 ac 1 sin(0 2 1k) -->
- Give `V1` a `dc` value of 0.5. The gain at small signals falls to
  4.20<!-- = low with V1 in 0 dc 0.5 ac 1 sin(0 0.2 1k) -->, because the amplifier now works where `tanh` is bent.
- Write a second pole: `{1, a, b}` as the last list is 1 + a s + b s².
  <!-- try: in amplifier.va: 1 / (2 * `M_PI * pole)} -> 1 / (`M_PI * pole), pow(1 / (2 * `M_PI * pole), 2)} -->

## Modules inside modules

A large block is easier to write from small ones. A module can place others, with a name for each. This one puts
two stages behind each other:

```verilog file=chain.va
`include "amplifier.va"

module chain(in, out);
    input in;
    output out;
    electrical in, out;
    parameter real gain = 20;                   // Of both stages together

    amplifier #(.gain(4), .pole(200k))        first(in, middle);
    amplifier #(.gain(gain / 4), .pole(200k)) second(.in(middle), .out(out));
endmodule
```

- `#(.gain(4))` sets a parameter of the stage. A value may depend on the parameters of the module around it.
- The nodes in parentheses belong to the ports in their order. `.in(middle)` names the port instead.
- `middle` connects the stages. It needs no declaration, as the ports there say that it is `electrical`.

```spice deck
Two stages in one module
.hdl "chain.va"
.model two chain gain=20
V1 in  0   dc 0 ac 1
N1 in  out two
R1 out 0   10k
.ac dec 50 10 10meg
.meas ac first     find vm(n1#middle) at=100
.meas ac both      find vm(out) at=100
.meas ac bandwidth when vm(out)=14.1421
.end
```

The first stage makes 4.000 V<!-- = first --> of 1 V and both together 20.00 V<!-- = both -->. The small signals of `.ac`
know no limit of 5 V. Each stage alone would reach 200 kHz. Two of them lose 3 dB together at 200 kHz · √(√2 − 1), which
is 128.7 kHz<!-- = bandwidth -->. In results, `n1#middle` is the node `middle` inside `N1`. A node inside the first stage would be `n1#first.name`.

## Question

`R1` loads the output of the amplifier. What happens to `v(out)` with `R1` at 1 Ω, and what is missing in the model?

<details>
<summary>Answer</summary>

Nothing happens: the output is an ideal voltage source and delivers any current. A real amplifier has a resistance at
its output and a limit for its current. The first is one more internal node, with the equations above, and
`I(b, out) <+ V(b, out) / rout;` between that node and the port. Leave such things out while they do not matter, and
add them before you trust a result about loads.

</details>
