.title Supply of 3.3 V
.netlist regulator.cir

.condition vin=9,15
.limit level target=3.3 tol=1.5% unit=V
.limit dip min=3.1 unit=V
.limit peak max=3.5 unit=V
* The supply gives no more than 1 A.
.limit current min=-1 max=0 unit=A

* For ohmic rank: what the makers promise, and for the reference also what the temperature does.
.tolerance vref tol=1.5% sigma=3
.tolerance r* tol=1% sigma=3
.tolerance c* tol=20%
* For ohmic faults: the chip and its current are no parts of the board.
.faults drift=50%
