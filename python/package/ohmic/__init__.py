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
from ohmic._ohmic import (
    Analysis,
    Circuit,
    Condition,
    Diagnostic,
    Fourier,
    Limit,
    Live,
    Optimum,
    Report,
    Result,
    Spread,
    Table,
    Worst,
    Yield,
    __version__,
    optimize,
    verify,
)

__all__ = [
    "Analysis",
    "Circuit",
    "Condition",
    "Diagnostic",
    "FailedTestWarning",
    "Fourier",
    "InternalError",
    "Limit",
    "Live",
    "NetlistError",
    "NetlistWarning",
    "OhmicError",
    "OhmicWarning",
    "Optimum",
    "Report",
    "Result",
    "SimulationError",
    "SimulationWarning",
    "Spread",
    "Table",
    "Worst",
    "Yield",
    "__version__",
    "optimize",
    "verify",
]
