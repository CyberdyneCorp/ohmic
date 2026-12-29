"""Simulate electronic circuits that are written as SPICE netlists.

>>> import ohmic
>>> circuit = ohmic.Circuit('''A voltage divider
... V1 in  0   9
... R1 in  out 2k
... R2 out 0   1k
... ''')
>>> print(f"{circuit.op()['v(out)']:.3f} V")
3.000 V

The guide is at https://cyberdynecorp.github.io/ohmic/docs/library/python/.
"""

from ohmic._errors import (
    FailedTestWarning,
    InternalError,
    NetlistError,
    NetlistWarning,
    OhmicError,
    OhmicWarning,
    SimulationError,
    SimulationWarning,
)
from ohmic._ohmic import Analysis, Circuit, Diagnostic, Fourier, Live, Result, Table, __version__

__all__ = [
    "Analysis",
    "Circuit",
    "Diagnostic",
    "FailedTestWarning",
    "Fourier",
    "InternalError",
    "Live",
    "NetlistError",
    "NetlistWarning",
    "OhmicError",
    "OhmicWarning",
    "Result",
    "SimulationError",
    "SimulationWarning",
    "Table",
    "__version__",
]
