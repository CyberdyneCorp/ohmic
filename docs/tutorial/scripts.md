# Scripts

`.step` repeats an analysis for values that you know in advance. A **script** can decide what to do
next from the last result. After this lesson you can write loops and conditions
around a simulation.

Scripts run only in the program on your computer, not on this page.
[Getting started](../guide/getting-started.md) tells how to install it. Save a netlist as
`divider.cir`, and type
`ohmic run divider.cir`.

## A loop

```spice deck
Which resistor gives half of the voltage
V1 in  0   10
R1 in  out 3k
R2 out 0   1k
.control
foreach value 1k 2k 3k 4k
  alter r2 = $value
  op
  echo $value gives $&v(out) V
end
.endc
.end
```

It prints:

```text output
1k gives 2.5 V
2k gives 4 V
3k gives 5 V
4k gives 5.71429 V
```

- The script stands between `.control` and `.endc`. Its commands have no dot in front: `op` and not
  `.op`.
- `foreach value ... end` repeats what is inside, with one value after the other.
- `alter` changes a part of the circuit.
- `$value` is the content of a variable. `$&v(out)` is a result.

## A decision

The next script looks for the capacitor that gives a filter a corner of 10 kHz. It takes the middle
of a range, measures, and goes on with the half in which the answer
must be. This is called **bisection**. Every step halves what is left, so 20 steps are enough for
any purpose.

```spice deck
Tune a filter to 10 kHz
V1 in  0   dc 0 ac 1
R1 in  out 1k
C1 out 0   10n
.control
let const.low  = 1n
let const.high = 100n
repeat 20
  let const.c = sqrt(low*high)
  alter c1 = $&const.c
  ac dec 50 100 1meg
  meas ac corner when vdb(out)=-3.0103
  if corner > 10k
    let const.low = c
  else
    let const.high = c
  end
end
echo C1 = $&const.c F gives $&corner Hz
.endc
.end
```

The last line that it prints:

```text output
C1 = 1.59154E-08 F gives 10000.1 Hz
```

By hand: C = 1 / (2π · 1 kΩ · 10 kHz) = 15.9155 nF.

- `let` makes a **vector**, a named result. Each analysis starts a new set of results, called a *plot*.
  What has to survive goes to the plot `const`, which always exists.
- `meas` is `.meas` without the dot. Its result, `corner`, can be used in the next line.
- `if` ... `else` ... `end` decides.

For this circuit you would not need a script, as the formula is known. For an oscillator with five
transistors there is none, and you can search in the same way.

## Script or program?

The language of scripts is that of ngspice, which has grown over decades. It is good for ten lines.
For more, use a real programming language: `ohmic run --json` prints results that any program can
read, a [server](../guide/server.md) answers requests, and in Rust you can use Ohmic as a
[library](../library/README.md).

## Question

In the second script, why does the middle of the range come from `sqrt(low*high)` and not from
`(low+high)/2`?

<details>
<summary>Answer</summary>

The range goes over two decades. The ordinary mean of 1 nF and 100 nF is 50.5 nF, so one half would
hold almost all of the decades. The square root of the product is 10 nF, right in
the middle when you count in factors. Both ways arrive, but this one treats small and large values
alike.

</details>
