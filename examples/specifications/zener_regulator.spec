* A regulator that fails under one of its conditions, as a calculation says.
*
* With 8 V and a load of 220 ohm, the divider of Rs and the load gives 8 V / 2 = 4 V. That is
* below the voltage of the diode, which does not conduct, so the output is 4 V. In the other
* three conditions the divider alone would give 6 V or more, and the diode holds the output.
*
* Try: ohmic verify examples/specifications/zener_regulator.spec
* It ends with exit code 3, because a limit is missed.
.title Zener regulator
.netlist zener_regulator.cir
.condition supply=8,12 load=220,1k
.limit output target=5.1 tol=5% unit=V
.limit power max=0.5 unit=W
