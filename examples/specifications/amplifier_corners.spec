* An amplifier over the corners of its process, temperatures and supplies: 27 conditions.
*
* The phase margin is measured here and not in the netlist. In the slow corner the
* transconductance is lowest, and it falls further with the temperature, so the bandwidth is
* worst there.
*
* Try: ohmic verify examples/specifications/amplifier_corners.spec
.title Two-stage CMOS amplifier
.netlist amplifier_corners.cir

.meas ac phase find vp(out) when vdb(out)=0 fall=1
.meas ac margin param='180 + phase*180/pi'

.corner typical
.corner slow lib tt=ss
.corner fast lib tt=ff
.condition temper=-40,27,125 supply=3.0,3.3,3.6

.limit gain min=60 unit=dB
.limit bandwidth min=20meg unit=Hz
.limit margin min=50 unit=deg
.limit current max=350u unit=A
* A tighter limit for the usual case.
.limit bandwidth min=30meg unit=Hz when corner=typical temper=27
