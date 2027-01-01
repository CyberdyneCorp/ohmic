.title The filter with parts that vary
.netlist sallen_key.cir
.corner board spread=1

.limit cutoff target=1k tol=5% unit=Hz
.limit peak max=0.5 unit=dB
.samples 2000 seed=1
