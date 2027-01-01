.title Low-pass filter for 1 kHz
.netlist sallen_key.cir

.variable r1 min=1k max=100k series=E24
.variable r2 min=1k max=100k series=E24
.variable c1 min=1n max=100n series=E6
.variable c2 min=1n max=100n series=E6

.limit cutoff target=1k tol=2% unit=Hz
.limit peak max=0.1 unit=dB
.limit stop max=-39 unit=dB
