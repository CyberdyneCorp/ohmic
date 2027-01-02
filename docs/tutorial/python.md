# Python

A script inside a netlist is good for ten lines. For more, let a real programming language ask the questions. After
this lesson you can run a circuit from Python, sweep it, plot it, and let the computer search for the values of a part
that you measured. At the end there is a short look at C, C++ and Go.

Python does not run on this page. The [guide to the package](../library/python.md#build-the-package) tells how to
install it, which takes one command and some minutes. You should have seen a little Python before.

## Run a circuit

The circuit is the amplifier of [lesson 8](transistors.md):

```python
import ohmic

amplifier = ohmic.Circuit("""An amplifier with one transistor
.param re=1k
VCC vcc 0 12
V1  in  0 dc 0 ac 1
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 {re}
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
""")

op = amplifier.op()
print(f"The collector is at {op['v(c)']:.2f} V")

ac = amplifier.ac("dec", 20, 10, "100meg")
gain = abs(ac["v(c)"])
print(f"{len(gain)} frequencies, highest gain {gain.max():.0f}")
```

It prints:

```text
The collector is at 5.51 V
141 frequencies, highest gain 233
```

- `ohmic.Circuit(...)` reads a netlist, here a text in three quotes. The analyses may be missing in it.
- `op()`, `ac(...)`, `dc(...)` and `tran(...)` run one and take the numbers of the statement with the same name.
- `ac["v(c)"]` is an **array**, a list of numbers to calculate with. `abs(...)` works on all of them at once.
  `ac.scale` holds the frequencies.

The numbers are those of lesson 8: it is the same simulator.

## Sweep and plot

How much gain is lost with another `RE`? `sweep` runs the circuit for each value, on all cores of the computer.
Matplotlib draws the result:

```python
import matplotlib.pyplot as plt
import ohmic

amplifier = ohmic.Circuit("""An amplifier with one transistor
.param re=1k
VCC vcc 0 12
V1  in  0 dc 0 ac 1
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 {re}
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
""")

figure, axes = plt.subplots()
for result in amplifier.sweep({"re": [500, 1000, 2000]}, ".op\n.ac dec 20 10 100meg"):
    ac = result["ac"]
    re = result.values["re"]
    axes.semilogx(ac.scale, ac["vdb(c)"], label=f"{re:.0f} Ω")
    level = result["op"]["v(c)"]
    print(f"{re:4.0f} Ω: collector at {level:.2f} V, gain {abs(ac['v(c)']).max():.0f}")
axes.set(xlabel="Frequency in Hz", ylabel="Gain in dB")
axes.legend()
figure.savefig("gain.png")
```

It prints:

```text
 500 Ω: collector at 1.28 V, gain 47
1000 Ω: collector at 5.51 V, gain 233
2000 Ω: collector at 8.65 V, gain 125
```

![Gain in decibels from 10 Hz to 100 MHz for three emitter resistors. All rise up to 1 kHz, are flat, and fall above 10 MHz. 1000 Ω gives 47 dB, 2000 Ω 42 dB and 500 Ω 33 dB.](gain.svg)

**By hand:** the gain is the collector current times `RC` / 25.9 mV. Twice the resistance means about half the current
and half the gain. So half the resistance should give twice the gain, but it gives the least. The operating point
tells why: with 500 Ω the collector is at 1.3 V, as low as the emitter. The transistor has no room left.

## Search for values

You measured a diode and want a model for it. Three parameters are unknown: `is`, `n` and `rs`. The idea is an old
one: change each parameter a little, see how the curve moves, and work out which changes together would bring it onto
the measured points. Repeat this until nothing improves.

```python
import numpy as np
import ohmic

# Measured with a power supply and two meters.
volts = [0.45, 0.50, 0.55, 0.60, 0.65, 0.70, 0.75]
amperes = [42e-6, 125e-6, 365e-6, 1.04e-3, 2.75e-3, 6.5e-3, 13.0e-3]

circuit = ohmic.Circuit("""A diode on a power supply
.param is=1n n=1.5 rs=1
V1 a 0 0
D1 a 0 mine
.model mine d(is={is} n={n} rs={rs})
.dc V1 0.45 0.75 0.05
""")
names = ["is", "n", "rs"]


def errors(result):
    """How far the current is off at each point. Logarithms treat small and large currents alike."""
    current = np.interp(volts, result["dc"].scale, -result["dc"]["i(v1)"])
    return np.log(current / amperes)


guess = np.array([1e-9, 1.5, 1.0])
for turn in range(5):
    # The guess itself, and then with one value at a time larger by 1 %.
    variants = [guess] + [guess * np.where(np.arange(3) == k, 1.01, 1) for k in range(3)]
    results = circuit.sweep([dict(zip(names, values)) for values in variants])
    now, *moved = [errors(result) for result in results]
    print(f"round {turn}: the worst point is off by a factor of {np.exp(abs(now).max()):.3f}")
    slopes = np.array([(one - now) / np.log(1.01) for one in moved]).T
    change = np.linalg.lstsq(slopes, -now)[0]
    guess = guess * np.exp(np.clip(change, -1, 1))

print(f".model mine d(is={guess[0]:.2g} n={guess[1]:.2f} rs={guess[2]:.1f})")
```

It prints:

```text
round 0: the worst point is off by a factor of 4.864
round 1: the worst point is off by a factor of 1.188
round 2: the worst point is off by a factor of 1.007
round 3: the worst point is off by a factor of 1.005
round 4: the worst point is off by a factor of 1.005
.model mine d(is=2.4e-09 n=1.78 rs=2.8)
```

- `lstsq` finds the changes that leave the smallest sum of squared errors. The method is called **least squares**.
- `clip` keeps the first steps short. A guess far away can point in a wrong direction.
- The last line goes straight into a netlist.

**By hand:** from 0.45 V to 0.50 V the current grows by a factor of 2.98. So 50 mV = n · 25.9 mV · ln 2.98, and n =
1.77. At such small currents `rs` does not matter yet. At the other end, a diode without `rs` would carry much more
than 13 mA at 0.75 V, and what is missing gives `rs`.

## The same from C and C++

A program for a microcontroller, a test stand or a game is not written in Python. It can have the simulator inside all the same. Here is the
sweep from above in C++:

```cpp
#include <algorithm>
#include <complex>
#include <iomanip>
#include <iostream>

#include "ohmic.hpp"

int main() {
    const auto amplifier = ohmic::Circuit::from_text(R"(An amplifier with one transistor
.param re=1k
VCC vcc 0 12
V1  in  0 dc 0 ac 1
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 {re}
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
.op
.ac dec 20 10 100meg
)");
    const auto results = amplifier.sweep({{"re", {500, 1000, 2000}}});
    for (std::size_t point = 0; point < results.size(); ++point) {
        const auto op = results.analysis("op", point);
        const auto ac = results.analysis("ac", point);
        double gain = 0;
        for (const std::complex<double> output : ac.complex("v(c)")) {
            gain = std::max(gain, std::abs(output));
        }
        std::cout << std::fixed << std::setprecision(2) << "collector at " << op.real("v(c)")[0]
                  << " V, gain " << std::setprecision(0) << gain << '\n';
    }
}
```

It prints:

```text
collector at 1.28 V, gain 47
collector at 5.51 V, gain 233
collector at 8.65 V, gain 125
```

- The library is built from source, with one command, and the compiler needs to know where it is. [The guide](../library/c.md#build-it) has the lines for a plain
  compiler, CMake and pkg-config.
- `complex("v(c)")` is a view of the numbers of the simulator, not a copy. It lives as long as the results.
- An error in the netlist is an exception of the type `ohmic::Error`, with the message that you know.
- There is an interface for C, too. It returns a status where C++ throws, and you free what you get.

And once more in Go:

```go
// The gain of an amplifier for three resistors.
package main

import (
	"context"
	"fmt"
	"log"
	"math/cmplx"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `An amplifier with one transistor
.param re=1k
VCC vcc 0 12
V1  in  0 dc 0 ac 1
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 {re}
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
.op
.ac dec 20 10 100meg
`

// must ends the program after an error, which is good enough for a short one.
func must[T any](value T, err error) T {
	if err != nil {
		log.Fatal(err)
	}
	return value
}

func main() {
	ctx := context.Background()
	circuit := must(ohmic.Parse(ctx, netlist, nil))
	defer circuit.Close()
	axes := []ohmic.Axis{{Name: "re", Values: []float64{500, 1000, 2000}}}
	results := must(circuit.Sweep(ctx, axes, "", nil))
	defer results.Close()
	for index := range results.Len() {
		point := must(results.Point(index))
		level := must(must(point.Analysis("op")).Value("v(c)"))
		gain := 0.0
		for _, output := range must(must(point.Analysis("ac")).Complex("v(c)")) {
			gain = max(gain, cmplx.Abs(output))
		}
		fmt.Printf("collector at %.2f V, gain %.0f\n", level, gain)
	}
}
```

It prints:

```text
collector at 1.28 V, gain 47
collector at 5.51 V, gain 233
collector at 8.65 V, gain 125
```

- Here the numbers are copies in ordinary slices, which live as long as you need them. `Close` frees what the simulator holds.
- A `context.Context` stops a simulation that takes too long, and the rows so far are still there.
- [The guide](../library/go.md#install-it) tells how to build it.

A circuit can also run **beside** your program: it stops after each millisecond, your code looks at a voltage and sets a pin, and it goes on. So you can test the code of a
controller on the circuit that it will control, before either of them exists. The guide has
[a complete example](../library/c.md#a-circuit-beside-a-control-loop), and Python and Go can do it, too ([here](../library/python.md#step-by-step-beside-your-program) and [here](../library/go.md#a-circuit-beside-a-controller)).

## Script, Python or `ohmic sweep`?

| You want | Take |
| --- | --- |
| The same analysis for a few values | `.step` in the [netlist](sweeps.md) |
| Thousands of random circuits, and only their spread | [`ohmic sweep`](../guide/command-line.md#sweeps) |
| A few decisions, in a file that ngspice understands too | A [script](scripts.md) |
| Plots, searches, measured data | Python |
| A simulation inside of a program that exists already | [C or C++](../library/c.md), [Go](../library/go.md) or [Rust](../library/README.md) |

## Question

The search found its parameters from seven points between 0.45 V and 0.75 V. May you use the model at −50 V, or at 85
°C?

<details>
<summary>Answer</summary>

No. Nothing in the measurement says anything about the reverse direction or another temperature. The model will give
numbers there, from the default values of the other parameters, and they will look as exact as all others. A fitted
model is good where it was measured.

</details>
