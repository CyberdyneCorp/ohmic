# Modules with analog and digital parts

This note says how `ohmic-verilog` and `ohmic-veriloga` read one `.vams` file together. The language is the one of the Verilog-AMS
Language Reference Manual 2.4 (chapters 3, 5, 6, 7 and 8). What users can write is in `docs/guide/verilog-ams.md`.

## One element, two halves

    .hdl "adc.vams"
    N1 in clk out adc bits=8

An `N` element of a mixed module becomes one device of `ohmic-veriloga` and one machine of `ohmic-verilog`. There is no third compiler.
The digital one reads the whole file and writes the hierarchy out, as it does for `.v`. It does not look into analog code: a small
scanner keeps each `analog` block, branch and analog function as the tokens that it consists of. While the hierarchy is written out,
these tokens are collected with the names of their instance in front (`x1.gain`), and make up one flat module without instances. That
one goes to the analog compiler, which gets tokens in place of text. The tokens keep their places, so messages of both compilers
point into the file.

On the way the tokens are rewritten: parameters become numbers, `genvar` loops are unrolled, digital expressions become outside variables,
and `$realtime` becomes `$abstime` in the unit of the module. `$param_given` is a number too. A marker in front of the code of each instance
(`PART`) keeps unnamed branches apart: two instances that contribute a voltage and a current to the same two nodes stay two branches.

Why flat? The analog compiler knows no hierarchy, and Newton's method gains nothing from one. Nets that meet are one node by their
name, so no matrix has more unknowns than needed. The digital side is flat already.

A design without anything digital (`Design::is_digital`) gets no machine. Its element is a device alone, so the circuit has no events, and the
periodic analyses take it. A `.va` file writes its hierarchy out in the analog compiler itself, where parameters stay variable
([design](../ohmic-veriloga/DESIGN.md#modules-inside-modules)).

`.v` files are digital Verilog. All others go to the analog compiler, except `.vams` files with `always`, `initial`, `assign`, `reg`,
`wire`, `posedge`, `negedge`, instances, `connectmodule`, `connectrules`, or a net of a discrete discipline such as `logic`. The rule is about
what Verilog-A does not have, so no file changes its meaning. A variable may still be called `logic`, which is not a reserved word.

## The border

Both halves meet in numbers only. Each number has a slot among the drives of the circuit, where kept variables already are.

- **From digital to analog.** A net, `reg`, `integer` or `real` of the digital half that analog code reads is an *outside variable* of
  the analog module. The digital half writes its slot. A value with bits that are `x` or `z` is written as the largest number. The
  analog half reads it as 0, and ends the simulation with an error if the statement is reached at an accepted point. `===` with a
  literal, and single bits, are worked out by the digital half, and are outside variables of their own.
- **From analog to digital.** A variable that analog code assigns is kept in a slot, as if an event had read it. A probe such as
  `V(in)` in digital code becomes such a variable, with one added analog statement that assigns it.
- **Events.** `@(posedge d)` in analog code waits for a counter that the digital half raises, and `@(cross(...))` in digital code for
  one that the analog half raises. The word in front of the parentheses chooses the half, so no other rule is needed.

Variables of the analog half are 0 for the digital one until it hears of them (LRM 3.2), and the change to their first value wakes what waits for it.

Each variable belongs to the half that assigns it (LRM 7.2.2 and 7.3). An assignment in the other half is an error with both places.

## Time

The digital half of a mixed module can read voltages, so it can run only when the solution at its time is known. Other modules run
while a step is tried. This one is marked, and the mark ends the step there. At an accepted point:

1. Bridges and digital devices take the point.
2. Each analog half finds its crossings and timers, and carries out what follows them.
3. The marked digital halves run at this time, and see the variables of step 2.
4. If that changed an outside variable that analog code waits for, those statements run, and step 3 follows again.

Values that changed count from the next point. The point is a corner, so the change is a jump, as with kept variables. Nothing of this
happens before a step is accepted, so a rejected step cannot leave a trace. Halves that keep waking each other at one time end the
simulation with an error. The clocks differ: digital code sees the last tick before the point, and `$abstime` the time itself.

At an operating point both halves alternate until nothing changes, as LRM 8.4 asks. The digital one starts again in each round with the newest
numbers of the analog one. On the way it may count edges that are none in the end, so the analog half looks at counters only when everything else rests.
The other way, the machine repeats the events of `cross`, `above` and `timer` in the order in which they came, as the last of two that set one variable has to win.
The price is that a chain of events which crosses the border several times at time zero shows only its last state.

## Where a digital port meets an analog net

A net that `electrical` or another continuous discipline declares is analog. One without a discipline is digital if digital code uses it.
If it only connects instances, it is analog when one of the ports is (LRM 7.4, basic mode).

Pins of the element meet the nodes of the netlist through the bridges that digital modules have: `vhigh`, `vlow`, thresholds, 50 ohms.
Inside the hierarchy, without `connectrules`, the same bridges are used: the analog net and the digital signal both get a hidden pin.
So the numbers are equal by construction. With `connectrules`, the matching connect module is placed there as one more instance:
one for all digital ports of one kind at a net if the rule is `merged`, else one for each port. A net with ports in both directions gets one for each
port in any case, since a shared digital side would let the ports hear themselves.

## Nets with real numbers

A `wreal` (LRM 3.7) is a signal of the digital store like any other, with 64 bits for each number and a mark. A range makes an array. So delays, events,
undo, dumps and bounds needed nothing new, and a design without such nets is the same as before.

- **Which wires become one.** LRM 3.7 says that a `wire` at a `wreal` port is one. That is looked up through the hierarchy before a module is
  written out, as the discipline of a net is. An analog net stays analog, and meets the numbers of its ports.
- **Drivers.** LRM 6.5.3 allows one, and the second one is an error of the elaboration. `wrealZState` is not in the manual, and no public document defines
  how several numbers become one. So only a module that uses this state may have more drivers, and the result is defined just where it is beyond doubt: one
  number. Two of them are found at the end of a point of time, since drivers that hand over in different regions overlap for a moment.
- **No number.** The two states are quiet NaNs with bits of their own (`open.rs`). They pass through assignments and ports untouched. Calculations could
  lose the bits, and differently on each processor, so a NaN that comes from one of them is replaced by `wrealXState`.

In the netlist, numbers live in `Reals` of `ohmic-event`, with those of XSPICE. The output of a module is a device there whose value comes from outside. The kernel
keeps a copy of the numbers that modules read; at each time the numbers change first, then the modules run.

A pin on an analog node reads it through a *probe*. A module with one is treated like a mixed module: its events end the time step, and it runs at
the accepted point with the exact voltage. That is why the voltage needs no interpolation, and why nothing has to be undone. Between events, the
voltage is compared with the last number that was sent. The manual has no built-in connect modules for `wreal`; its example uses `absdelta`, and `vdelta` is that
distance. The step is not cut at the crossing of `vdelta`, as the manual asks of `absdelta` too.

At an operating point the kernel and the numbers alternate up to 1000 times, and the solver and the event side 300 times more than without probes. A voltage that
differs by less than one part in 10^9 counts as the same, or a loop would never end.

## What is left out

Parts that are missing are errors with their name. The guide has the list.
