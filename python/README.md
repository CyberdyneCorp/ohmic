# Ohmic for Python

Simulate SPICE netlists from Python and get the results as NumPy arrays.

```python
import ohmic

circuit = ohmic.Circuit("""A capacitor charges
.param r=1k
V1 in  0   pulse(0 10 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
""")

tran = circuit.tran("10u", "5m")
print(tran.scale.shape, tran["v(out)"].max())
```

The package is not on PyPI. The [guide](https://cyberdynecorp.github.io/ohmic/docs/library/python/) shows how to build it, and
everything that it does. From this folder, with Rust and in a virtual environment:

```sh
pip install .
```

`just python-test` in the folder above builds the package and runs all of its tests in a virtual environment of its own.
