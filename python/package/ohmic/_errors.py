"""Exceptions and warnings of Ohmic."""

from __future__ import annotations

from collections.abc import Sequence
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from ohmic._ohmic import Diagnostic, Result


class OhmicError(Exception):
    """The base of all exceptions that only Ohmic raises."""

    __module__ = "ohmic"


class NetlistError(OhmicError):
    """A netlist has errors. The message has a line for each, with file, line and column."""

    __module__ = "ohmic"

    #: Every message about the netlist, warnings included.
    diagnostics: tuple[Diagnostic, ...]

    def __init__(self, message: str, diagnostics: Sequence[Diagnostic] = ()) -> None:
        super().__init__(message)
        self.diagnostics = tuple(diagnostics)


class SimulationError(OhmicError):
    """An analysis failed, for example because it did not converge."""

    __module__ = "ohmic"

    #: What there is all the same: the other analyses and points, and the rows before the failure.
    results: list[Result]

    def __init__(self, message: str, results: Sequence[Result] = ()) -> None:
        super().__init__(message)
        self.results = list(results)


class InternalError(OhmicError):
    """Ohmic has a mistake. Please report it with the netlist."""

    __module__ = "ohmic"


class OhmicWarning(UserWarning):
    """The base of all warnings of Ohmic."""

    __module__ = "ohmic"


class NetlistWarning(OhmicWarning):
    """Something in a netlist has no effect or may surprise."""

    __module__ = "ohmic"


class SimulationWarning(OhmicWarning):
    """Something to know about a result that is there all the same."""

    __module__ = "ohmic"


class FailedTestWarning(SimulationWarning):
    """An assertion, $error or $fatal of a module in SystemVerilog says that a test has failed."""

    __module__ = "ohmic"
