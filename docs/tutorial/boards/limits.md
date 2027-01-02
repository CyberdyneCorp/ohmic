# Tolerances, temperatures and limits

One simulation with typical values shows one board, and nobody will ever build exactly that one. After this lesson you can write down what the
board must do, let the computer check it under all conditions, say how many of a thousand boards will be good, and see what a broken part does.

You need the [program](../../guide/getting-started.md) for this lesson. The page runs only the circuit itself.

## The circuit gets parameters

What can change becomes a `.param`. The input and the load are conditions. `spread` switches the tolerances of the parts on: it is 0 here, so the
circuit is the typical one.

```spice file=regulator.lib
* VR25: a regulator with three pins. It draws current from K to A as soon as REF is 2.5 V above A.
* Pins: K A REF
.subckt VR25 K A REF params: VREF=2.495
* 2 uA flow into the pin REF
RIN REF A 1.25meg
CIN REF A 5p
* An amplifier of 2.5 A/V, which gets weaker above 2 kHz
G1 A N value={2.5m*(V(REF,A)-VREF)}
R1 N A 1k
C1 N A 80n
* The output draws up to 100 mA, and never gives any
G2 K A value={min(max(V(N,A),0),0.1)*(1-exp(-max(V(K,A),0)/0.3))}
.ends

* NF60: a power MOSFET for 60 V
.model NF60 vdmos nchan vto=2.8 kp=12 rd=30m rs=10m rg=5 lambda=3m
+ cgs=0.6n cgdmax=0.6n cgdmin=40p cjo=0.4n is=10p tcvth=5m
```

```spice deck
The regulator with parts that vary
.include "regulator.lib"
.param vin=12 rload=11 r1=3.3k spread=0
V1  in   0    {vin}
M1  in   gate out NF60
R3  in   gate 1k
* 2.495 V within 1 %, and up to 15 mV more for the temperature
XU1 gate 0    ref VR25 VREF={2.495 + spread*(agauss(0, 25m, 3) + aunif(0, 15m))}
R1  out  ref  {r1*(1 + spread*agauss(0, 0.01, 3))}
R2  ref  0    {10k*(1 + spread*agauss(0, 0.01, 3))}
RL  out  0    {rload}
.op
.meas op level find v(out)
.end
```

<!-- saved as regulator.cir -->

- `agauss(0, 25m, 3)` draws a number around 0 that is within 25 mV for three **standard deviations**: of 1000 parts, 997 are.
- `aunif(0, 15m)` draws any number between −15 mV and 15 mV, each as likely as the others. We take it for the temperature, because the data sheet says how
  much VREF may change, but not in which direction.

The output is 3.328 V<!-- = level -->. With `spread=1` every run is another board.
<!-- try: with .param vin=12 rload=11 r1=3.3k spread=1 -->

## Write down what you want

The chip on the board wants 3.3 V within 1.5 %. The input may be 9 V to 15 V, the load 0.5 A or nearly nothing, and the box gets cold and hot. Save the netlist as `regulator.cir`,
and write this beside it:

```text file=supply.spec
.title Supply of 3.3 V
.netlist regulator.cir
.condition vin=9,12,15 rload=6.6,3.3k temper=-20,25,70
.limit level target=3.3 tol=1.5% unit=V
```

This is a **specification**. `.condition` lists values, and every combination is simulated. `.limit` names a measurement of the netlist and says what it has to be.

```sh
ohmic verify supply.spec
```

```text
Supply of 3.3 V
  result  limit  required             worst      margin  where
  pass    level  3.3 V +- 49.5 mV  3.3299 V  19.6024 mV  condition 6 (vin=15, rload=3.3k, temper=-20)

pass: 1 limit at 18 simulated points
```

Every one of the 18 combinations is good. The **margin** is how far the worst one is from the limit: 20 mV of the 49.5 mV that are allowed. More than half is used up, and
no part has varied yet. Remember that our model has no temperature for VREF, so these three temperatures test only the MOSFET.

## Two hundred boards

Now the parts vary. A second specification has `spread=1` in a **corner**, which is a name for a set of parameters, and asks for 200 random boards:

```text file=yield.spec
.title Supply of 3.3 V with parts that vary
.netlist regulator.cir
.corner board spread=1
.condition rload=6.6,3.3k
.limit level target=3.3 tol=1.5% unit=V
.samples 200 seed=1 yield=96%
```

```sh
ohmic verify yield.spec
```

```text
Supply of 3.3 V with parts that vary
  result  limit  required             worst       margin  where
  MISSED  level  3.3 V +- 49.5 mV  3.3778 V  -28.2994 mV  sample 49, condition 2 (board: rload=3.3k, spread=1)

Spread of the samples
  limit  required           yield  95 % interval              mean     std dev   Cpk  where Cpk is lowest
  level  3.3 V +- 49.5 mV  92.5 %  87.932 % to 95.742 %  3.32655 V  16.0107 mV  0.48  condition 2 (board: rload=3.3k, spread=1)
  Cpk says how far the nearest limit is, in units of 3 std dev. It tells the yield only for a normal distribution.

Yield: 92.5 % (185 of 200 samples keep every limit under every condition), 87.932 % to 95.742 % with 95 % confidence
Required yield: 96 %

MISSED: 1 of 1 limit at 400 simulated points
To look at the worst point: ohmic verify yield.spec --condition 2 --sample 49 --waveforms worst.raw
```

Only 92.5 % of the boards are good. Their share is called the **yield**. 200 boards are a sample, so the true value is not exactly this, but between 88 % and
96 %. Without this test, every thirteenth board would have come back.

## Look before you pay

The first idea is to buy better parts. Read the table first. The mean is 3.327 V, and it should be 3.300 V. The boards are spread around the wrong place, and
the upper ones fall over the edge.

The series E24 has nothing between 3.3 kΩ and 3.0 kΩ, but resistors with 1 % come in the finer series E96, which has 3.24 kΩ. It costs the same:

```sh
ohmic verify yield.spec --param r1=3.24k
```

```text
Supply of 3.3 V with parts that vary
  result  limit  required              worst       margin  where
  pass    level  3.3 V +- 49.5 mV  3.36246 V  -12.9647 mV  sample 49, condition 2 (board: rload=3.3k, spread=1)

Spread of the samples
  limit  required          yield  95 % interval              mean    std dev   Cpk  where Cpk is lowest
  level  3.3 V +- 49.5 mV   99 %  96.435 % to 99.879 %  3.31146 V  15.927 mV  0.80  condition 2 (board: rload=3.3k, spread=1)
  Cpk says how far the nearest limit is, in units of 3 std dev. It tells the yield only for a normal distribution.

Yield: 99 % (198 of 200 samples keep every limit under every condition), 96.435 % to 99.879 % with 95 % confidence
Required yield: 96 %

pass: the yield is high enough, with 1 limit and 400 simulated points
```

The parts are as bad as before, and 99 % of the boards are good. The answer is now `pass`, because even the lower end of the interval is above the 96 % that we asked for. Two
boards of the 200 are still outside, and the column `margin` shows the worst of them.

## Which part is to blame?

The yield says how many boards fail, but not why. This command moves one part after the other to both ends of its tolerance:

```sh
ohmic rank yield.spec --param r1=3.24k --top 4
```

```text
Supply of 3.3 V with parts that vary

level: 3.31307 V, required 3.3 V +- 49.5 mV, condition 2 (board: rload=3.3k, spread=1)
  part           tolerance  at the top  at the bottom   share
  xu1[vref] (1)      +-25m   +33.15 mV      -33.15 mV  45.5 %
  xu1[vref] (2)      +-15m   +19.89 mV      -19.89 mV  49.1 %
  r2                 +-10m   -8.007 mV      +8.169 mV   2.7 %
  r1                 +-10m   +8.152 mV      -8.152 mV   2.7 %
  and 3 more; --top 0 shows all
  worst case 3.24388 V to 3.38243 V, beyond the limit by 32.93 mV; spread 16.39 mV (1 std dev)
  Tighten first: xu1[vref] (1)

3 parts without a tolerance changed by an assumed 1 %, which the sums leave out.

Not changed, as they have no single value: m1

pass without any change, but the worst case breaks 1 of 1 limit, after 32 simulations
```

`XU1` has two tolerances, its own 1 % and the temperature. Together they are 95 % of the spread, and R1 and R2 hardly count. Resistors with 0.1 % would be wasted money: if the supply has to be better, buy a better regulator.

## And if a part fails?

A part can also break, or its joint. The question is then no longer 1.5 %, but whether the chip survives: it stands 3.6 V. Nor may the board draw more than 2 A. Save this as `faults.spec`:

```text file=faults.spec
.title Supply of 3.3 V with a fault
.netlist regulator.cir
.meas op current find i(v1)
.limit level max=3.6 unit=V
.limit current min=-2 unit=A
```

```sh
ohmic faults faults.spec
```

```text
Supply of 3.3 V with a fault
  result     fault            what                                                      beyond  worst in
  MISSED     rl short         current -170.61 A, required >= -2 A                       8431 %  condition 1 (as in the netlist)
  MISSED     m1 d-s short     level 11.9891 V, required <= 3.6 V                         233 %  condition 1 (as in the netlist)
  MISSED     r1 open          level 8.83056 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  MISSED     xu1 a open       level 8.8304 V, required <= 3.6 V                          145 %  condition 1 (as in the netlist)
  MISSED     xu1 ref open     level 8.8304 V, required <= 3.6 V                          145 %  condition 1 (as in the netlist)
  MISSED     xu1 k open       level 8.83039 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  MISSED     xu1 a-ref short  level 8.82992 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  MISSED     r2 short         level 8.82992 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  MISSED     m1 d-g short     level 8.82942 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  MISSED     r3 short         level 8.82942 V, required <= 3.6 V                         145 %  condition 1 (as in the netlist)
  NOT KNOWN  m1 g open        the open pin floats, and the part depends on its voltage       -  condition 1 (as in the netlist)

Faults that no limit notices:
  nothing wrong to be seen: m1 d open, m1 s open, m1 g-s short, r3 open, xu1 k-a short, xu1 k-ref short, r1 short, r2 open, rl open

Without faults: v1

No ratings were compared. With `.ratings`, the netlist has a table of them.

MISSED: 20 faults after 31 simulations: 10 beyond a limit, 0 only beyond a rating, 1 not known, 9 without a trace
```

Every line is one fault: a pin that is open, or two pins that touch. Most faults of this circuit end with nearly the whole input at the chip. That is the nature of a linear regulator, whose transistor lies between the two. If the chip is expensive, it
needs a fuse and a part that shorts the output above 3.6 V.

With the gate open, nobody can say what M1 does, so the answer is `NOT KNOWN`, and not a pass. This table helps to ask the right questions. Whether a product is safe is decided by people, with [more than this](../../guide/what-if.md#this-is-not-an-fmea).

## By hand

- 1 % as three standard deviations is 0.33 % for one, so VREF has 8.3 mV, and the output 1.33 times as much: 11 mV.
- The temperature adds ±15 mV · 1.33 = ±20 mV. For numbers that are all equally likely, the standard deviation is this divided by √3: 11.5 mV.
- R1 and R2 count with a quarter of their tolerance, since most of the output lies at R2: 2.7 mV each.

Such parts add up as the root of the sum of squares: √(11² + 11.5² + 2.7² + 2.7²) = 16.4 mV. The program found 16.0 mV with its 200 boards.

## Worst case or yield?

| | Every part at its worst at once | Random parts |
| --- | --- | --- |
| Says | No board is ever outside | How many are outside |
| Costs | Parts that are better than needed | Some boards that fail |
| Take it for | A few boards, and where a failure is dangerous | Many boards that are tested one by one |

## Question

A colleague runs `yield.spec` with `.samples 20` and all 20 boards are good. He says: the yield is 100 %. What do you answer?

<details>
<summary>Answer</summary>

With a yield of 92.5 %, 20 good boards in a row happen in 0.925²⁰ = 21 % of all tries. So his result does not even exclude the bad circuit. `ohmic verify` prints the interval for this reason: for 20 good ones of
20 it begins at 83 %. To show a yield of 99 % with 95 % confidence takes some 370 boards without a failure.

</details>

All statements are in the guide to [limits, corners and yield](../../guide/specifications.md). A shell script or a CI server can use the exit code: it is 0 only if everything passes.
