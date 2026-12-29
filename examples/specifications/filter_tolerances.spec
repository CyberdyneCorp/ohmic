* A filter whose parts have tolerances: how many of them are good?
*
* The corner frequency is 1 / (2 pi r c). It is within 5 % of 1.59155 kHz if r * c is between
* 1 / 1.05 and 1 / 0.95 of its nominal value. An integral over both normal distributions gives a
* yield of 97.42 %.
* The attenuation at 10 kHz is 16.07 dB, and the limit of 15 dB is more than 5 standard deviations away.
*
* Try: ohmic verify examples/specifications/filter_tolerances.spec
.title RC low-pass filter with tolerances
.netlist filter_tolerances.cir

.corner production spread=1

.limit corner target=1.59155k tol=5% unit=Hz
.limit stop max=-15 unit=dB

.samples 4000 seed=1 yield=95%
