# Ohmic documentation

Ohmic simulates electronic circuits. You describe a circuit as text, a *netlist*, and Ohmic computes its voltages
and currents. The way to write netlists is called SPICE, after a program from 1973 whose language most simulators
still share.

Here is a whole circuit: a battery of 9 V and two resistors that divide its voltage.

```spice deck
A voltage divider
V1 in  0   9
R1 in  out 2k
R2 out 0   1k
.op
.end
```

On the web page you can press **Run**, and the voltages appear below the netlist: `v(out)` is 3.000 V<!-- = op v(out) -->.
**Change** lets you try other values. The circuit is simulated on your own computer, in the browser.

## Where to go

| You want to | Read |
| --- | --- |
| Learn SPICE from the beginning | [Learn SPICE](tutorial/README.md) |
| Read and write any netlist | [The SPICE language](tutorial/README.md#the-spice-language), a course in six lessons |
| Write models of your own | [Verilog-A and Verilog-AMS](tutorial/README.md#verilog-a-and-verilog-ams), a course in seventeen lessons |
| Simulate a board or a chip | [Simulating a board](tutorial/README.md#simulating-a-board), [simulating a chip](tutorial/README.md#simulating-a-chip), two short courses |
| Simulate analog and digital parts together | [Analog and digital together](tutorial/verilog-ams/mixed-simulation.md), the second half of that course |
| Know how Ohmic does something | [Guide](guide/README.md) |
| Look up a statement, an element or a model | [Reference](https://cyberdynecorp.github.io/ohmic/docs/reference/) |
| Simulate from your own program | [Library](library/README.md) |
| Move netlists from another simulator | [Differences from ngspice](guide/differences-from-ngspice.md), [dialects](guide/dialects.md) |
| Know how fast and how exact it is | [Performance](performance.md), [accuracy](guide/accuracy.md) |

To draw a circuit instead of writing it, open the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator).

## What it cannot do

Ohmic is young. There are no finished downloads yet, for example: the program and the packages for Python and C are built from their source. The [plan](plan.md) lists what is done and what is not, and
the page about [differences from ngspice](guide/differences-from-ngspice.md) names statements and models that do not
work. Ohmic never skips them in silence: you get an error or a warning.
