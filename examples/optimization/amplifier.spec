.title Amplifier with the smallest current
.netlist amplifier.cir

.variable rc min=100 max=100k scale=log
.variable re min=10 max=10k scale=log
.variable rb min=5k max=2meg series=E12

.condition temper=0,70
.limit gain min=28 unit=dB
.limit level min=5 max=8 unit=V
* The gain at 10 MHz is still within 3 dB.
.limit drop max=3 unit=dB
.minimize current unit=A
