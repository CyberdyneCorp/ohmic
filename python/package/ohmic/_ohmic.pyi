"""The compiled part of the package `ohmic`."""

from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from os import PathLike
from typing import Any, Literal, SupportsFloat, SupportsIndex, TypeAlias, final

import numpy as np
from numpy.typing import NDArray

__all__ = [
    "Analysis",
    "Circuit",
    "Condition",
    "Diagnostic",
    "Effect",
    "Fault",
    "FaultReport",
    "Fourier",
    "Limit",
    "Live",
    "Optimum",
    "Ranked",
    "Ranking",
    "Report",
    "Result",
    "Spread",
    "Table",
    "Worst",
    "Yield",
    "__version__",
    "faults",
    "optimize",
    "rank",
    "verify",
]

__version__: str

# A number, or text with a SPICE suffix such as '4.7k'.
_Number: TypeAlias = SupportsFloat | SupportsIndex | str
_Path: TypeAlias = str | PathLike[str]
_Dialect: TypeAlias = Literal["ngspice", "hspice", "pspice", "ltspice"]
_Spacing: TypeAlias = Literal["dec", "oct", "lin"]
_Progress: TypeAlias = Callable[[float], object]
_Status: TypeAlias = Literal["pass", "missed", "undecided"]
_Floats: TypeAlias = NDArray[np.float64]

@final
class Circuit:
    """A circuit that was read from a netlist.

    Circuit(text) reads the text of a netlist, and Circuit.open(path) a file. A circuit never
    changes, so several threads can use it: with_values() and with_analyses() return new ones.

    params gives values to .param statements, and dialect is ngspice, hspice, pspice or ltspice.
    path is the name of the text in messages, and included files are looked for in its folder.
    """
    def __new__(
        cls,
        text: str,
        *,
        params: Mapping[str, _Number] | None = None,
        dialect: _Dialect | None = None,
        path: _Path | None = None,
    ) -> Circuit: ...
    @staticmethod
    def open(
        path: _Path,
        *,
        params: Mapping[str, _Number] | None = None,
        dialect: _Dialect | None = None,
    ) -> Circuit:
        """Read the netlist in a file."""
    @property
    def title(self) -> str:
        """The first line of the netlist."""
    @property
    def dialect(self) -> _Dialect:
        """The program whose language the netlist is read in."""
    @property
    def analyses(self) -> tuple[str, ...]:
        """The names of the analyses that the netlist asks for, such as 'tran'."""
    @property
    def parameters(self) -> dict[str, float]:
        """The values of all .param statements. 'temper' is the temperature in degrees Celsius."""
    @property
    def diagnostics(self) -> tuple[Diagnostic, ...]:
        """The warnings about the netlist."""
    @property
    def notes(self) -> tuple[str, ...]:
        """The Verilog-A sources that were read in place of the compiled models of pre_osdi."""
    def with_values(
        self, values: Mapping[str, _Number] | None = None, /, **named: _Number
    ) -> Circuit:
        """Return this circuit with other values.

        A name such as 'r' is a .param, and everything computed from it follows. 'r2[r]' or
        'x1.m1[w]' is a value of one device, which is faster, as the netlist is not compiled again.
        """
    def with_analyses(self, analyses: str | Iterable[str]) -> Circuit:
        """Return this circuit with other analyses.

        analyses is text such as '.tran 1u 1m', with one statement on each line, or a list of texts.
        """
    def run(
        self,
        analyses: str | Iterable[str] | None = None,
        *,
        signals: Iterable[str] | None = None,
        progress: _Progress | None = None,
        check: bool = True,
    ) -> Result:
        """Run analyses and return their results.

        Without analyses, all of the netlist run. A name such as 'tran' chooses those of the netlist
        with this name, and text such as '.tran 1u 1m' takes their place, one on each line.
        'op' works for every netlist. For a netlist with .step, use sweep().

        signals names the signals to keep; without it, all are kept. progress is called with the
        part that is done, from 0 to 1, a few times each second. An exception from it stops the
        run. If an analysis fails there is a SimulationError, or with check=False the result has
        its message in error.
        """
    def sweep(
        self,
        values: Mapping[str, Iterable[_Number]] | Iterable[Mapping[str, _Number]] | None = None,
        analyses: str | Iterable[str] | None = None,
        *,
        signals: Iterable[str] | None = None,
        jobs: int = 0,
        progress: _Progress | None = None,
        check: bool = True,
    ) -> list[Result]:
        """Run analyses for many values, on several cores, and return a list of results.

        values is a mapping such as {'r': [1e3, 2e3], 'c': [1e-9, 2e-9]}, for all combinations with
        the first name varying fastest, or a list of mappings such as [{'r': 1e3, 'c': 1e-9}],
        one for each result. Names are those of with_values(). The .step statements of the netlist
        multiply the points, except for a parameter in values. Without values they are the sweep.

        jobs is the number of threads, and 0 means one for each core. The rest is as for run().
        """
    def op(self) -> Analysis:
        """Compute the operating point."""
    def dc(self, source: str, start: _Number, stop: _Number, step: _Number) -> Analysis:
        """Sweep the voltage or current of a source, or a resistor."""
    def ac(self, spacing: _Spacing, points: int, start: _Number, stop: _Number) -> Analysis:
        """Compute the response to small signals over frequency.

        spacing is 'dec' or 'oct' with the points of each decade or octave, or 'lin' with all points.
        """
    def tran(
        self,
        step: _Number,
        stop: _Number,
        start: _Number | None = None,
        max_step: _Number | None = None,
        *,
        uic: bool = False,
    ) -> Analysis:
        """Compute waveforms over time.

        The arguments have the order of .tran. step is the interval of interest: the simulator chooses
        its own steps, at most max_step. With uic=True it starts from the given initial conditions
        in place of the operating point. The dialect of HSPICE has neither start nor max_step.
        """
    def live(
        self,
        step: _Number,
        stop: _Number,
        max_step: _Number | None = None,
        *,
        uic: bool = False,
    ) -> Live:
        """Begin a transient analysis that runs beside your program, in slices.

        It waits at time zero, at the operating point or with uic=True the given initial conditions.
        The arguments are those of tran(). Without max_step the longest step is step or a fiftieth of
        stop, whichever is less. If nobody knows the end, choose a stop that surely suffices, such as an hour.
        """
    def noise(
        self,
        output: str,
        source: str,
        spacing: _Spacing,
        points: int,
        start: _Number,
        stop: _Number,
    ) -> Analysis:
        """Compute the noise of an output such as 'v(out)' over frequency.

        source is the input that inoise_spectrum refers to. The rest is as for ac().
        """

@final
class Live:
    """A transient analysis that runs beside your program, one slice of time after the other.

    Circuit.live() begins one, and it waits at time zero. Before each go_on(), drive() says what the
    sources written with external do, and afterwards live['v(out)'] is the present value of a signal,
    with the names of a Table.
    """
    @property
    def time(self) -> float:
        """The present time in seconds."""
    @property
    def ended(self) -> bool:
        """Whether the analysis has ended: at its stop time, or because a slice failed or was stopped."""
    def drive(self, source: str, points: Sequence[tuple[_Number, _Number]]) -> None:
        """Let a source written with external follow these pairs of time and value.

        Between them are straight lines, and two values at one time are a jump. They replace what
        the source was told for the time from the first of them on, and it keeps the last value.
        """
    def set_resistance(self, source: str, ohms: _Number) -> None:
        """Change the resistance in series with a voltage source written with external.

        math.inf disconnects the source.
        """
    def go_on(self, until: _Number) -> Table:
        """Go on until a time in seconds, and return the rows of this slice.

        The last row is at exactly this time, or at the stop time if that comes first. A time that
        has passed adds no rows. Only the last slice is complete: it reaches the stop time.
        """
    def __getitem__(self, signal: str, /) -> float: ...

@final
class Result:
    """The results of one circuit: its analyses, by name or by number.

    result['tran'] is the transient analysis, and result[0] the first analysis.
    """
    @property
    def values(self) -> dict[str, float]:
        """The values that differ from the circuit, such as {'r': 1000.0}."""
    @property
    def name(self) -> str | None:
        """The title of an .alter block, or None."""
    @property
    def error(self) -> str | None:
        """Why there are no analyses, or None."""
    def __getitem__(self, key: str | int, /) -> Analysis: ...
    def __contains__(self, key: object, /) -> bool: ...
    def __iter__(self) -> Iterator[Analysis]: ...
    def __len__(self) -> int: ...

@final
class Analysis:
    """The results of one analysis: signals by name, measurements and more.

    analysis['v(out)'] finds a signal as a Table does. Most analyses have one table, and a signal that is
    in several has to be taken from one of tables.
    """
    @property
    def name(self) -> str:
        """The name of the statement, such as 'tran'."""
    @property
    def tables(self) -> dict[str, Table]:
        """The tables by name, such as 'noise' and 'integrated noise'."""
    @property
    def measurements(self) -> dict[str, float]:
        """The results of .meas by name. One without a value is nan, and a warning says why."""
    @property
    def fourier(self) -> tuple[Fourier, ...]:
        """The results of .four, in the order of the netlist."""
    @property
    def messages(self) -> tuple[str, ...]:
        """What the models of devices write, such as with $strobe in Verilog-A."""
    @property
    def failures(self) -> tuple[str, ...]:
        """The tests in the circuit that have failed: assertions, $error and $fatal of modules in
        SystemVerilog. The results are there all the same."""
    @property
    def error(self) -> str | None:
        """Why the analysis stopped early, or None."""
    @property
    def scale(self) -> _Floats | None:
        """The time, frequency or swept value that the signals depend on, or None for single values."""
    def keys(self) -> list[str]:
        """Return the names of the signals of all tables."""
    def unit(self, signal: str) -> str:
        """Return the unit of a signal, such as 'V', or an empty text if it has none."""
    # Real or complex numbers, as the analysis has them.
    def __getitem__(self, signal: str, /) -> NDArray[Any]: ...
    def __contains__(self, signal: str, /) -> bool: ...
    def __iter__(self) -> Iterator[str]: ...
    def __len__(self) -> int: ...

@final
class Table:
    """The signals of an analysis by name, as read-only arrays.

    table['v(out)'] is an array with one value for each value of scale, or a single number (an array
    without dimensions) if there is no scale. Results of small signals are complex. The case of names
    does not matter, and they are those of .print: 'v(a,b)' is a difference, and 'vdb(out)',
    'vm(out)' and 'vp(out)' are decibels, magnitude and phase in radians. '@m1[gm]' is a value
    of a device, in results of op, dc and tran.
    """
    @property
    def name(self) -> str:
        """What the table holds, such as 'tran'. Some analyses have several, as noise has
        'noise' and 'integrated noise'.
        """
    @property
    def complete(self) -> bool:
        """Whether the analysis reached its end."""
    @property
    def scale(self) -> _Floats | None:
        """The time, frequency or swept value that the signals depend on, or None for single values."""
    def keys(self) -> list[str]:
        """Return the names of the signals. The scale comes first."""
    def unit(self, signal: str) -> str:
        """Return the unit of a signal, such as 'V', or an empty text if it has none."""
    @property
    def buses(self) -> dict[str, list[str]]:
        """The vectors at the pins of Verilog modules, such as 'n1.q', each with the names of its bits.
        The highest bit comes first.
        """
    def write_vcd(
        self, path: _Path, *, signals: Sequence[str] = ..., buses: Sequence[str] = ...
    ) -> None:
        """Write the digital signals of a transient analysis to a value change dump (VCD), which programs
        such as GTKWave show.

        Every change is at its own time, and the vectors of Verilog modules are vectors. signals names
        analog ones to add, or 'all'. buses shows bits as one signal: 'd[7:0]', or 'sum=c,s1,s0' with
        the highest bit first. Analog nodes count as 1 above the middle of their common range, or above
        the voltage after '@', as in 'd[7:0]@1.2'.
        """
    # Real or complex numbers, as the analysis has them.
    def __getitem__(self, signal: str, /) -> NDArray[Any]: ...
    def __contains__(self, signal: str, /) -> bool: ...
    def __iter__(self) -> Iterator[str]: ...
    def __len__(self) -> int: ...

@final
class Fourier:
    """The harmonics of a signal from a .four statement."""
    @property
    def signal(self) -> str:
        """The signal, such as 'v(out)'."""
    @property
    def frequency(self) -> float:
        """The frequency of the fundamental in hertz."""
    @property
    def dc(self) -> float:
        """The mean value."""
    @property
    def frequencies(self) -> _Floats:
        """The frequencies of the harmonics in hertz, from the fundamental up."""
    @property
    def magnitudes(self) -> _Floats:
        """The amplitudes, in the unit of the signal."""
    @property
    def phases(self) -> _Floats:
        """The phases in degrees."""
    @property
    def thd(self) -> float | None:
        """The total harmonic distortion in percent, or None without a fundamental."""

@final
class Diagnostic:
    """A message about a place in a netlist."""
    def __eq__(self, other: object, /) -> bool: ...
    def __hash__(self) -> int: ...
    @property
    def severity(self) -> Literal["error", "warning"]:
        """`error` or `warning`."""
    @property
    def code(self) -> str:
        """A code that stays the same between versions, such as `E0202`."""
    @property
    def message(self) -> str:
        """What is wrong."""
    @property
    def path(self) -> str:
        """The file, or the name that the text was given."""
    @property
    def line(self) -> int:
        """The line, from 1."""
    @property
    def column(self) -> int:
        """The column, from 1."""
    @property
    def help(self) -> str | None:
        """How to correct it, if that is known."""

@final
class Report:
    """The answer to a specification."""
    @property
    def title(self) -> str:
        """The title of the specification or its netlist."""
    @property
    def status(self) -> _Status:
        """'pass', 'missed' or 'undecided'."""
    @property
    def limits(self) -> list[Limit]:
        """The limits in the order of the specification."""
    @property
    def yield_(self) -> Yield | None:
        """The share of samples within all limits, if there are random samples."""
    @property
    def conditions(self) -> list[Condition]:
        """Every combination of corners and values."""
    @property
    def points(self) -> int:
        """How many points were simulated."""
    @property
    def failed_points(self) -> int:
        """How many of them gave no results. They count as failed for every limit."""
    @property
    def passed(self) -> bool:
        """Whether everything is within its limits, or the yield is high enough."""

@final
class Optimum:
    """The best values that a search has found."""
    @property
    def values(self) -> dict[str, float]:
        """The value of each variable, by its name in lower case."""
    @property
    def report(self) -> Report:
        """What these values give, as from `verify`."""
    @property
    def objective(self) -> float | None:
        """The worst value of the measurement to minimize or maximize, if there is one."""
    @property
    def passed(self) -> bool:
        """Whether every limit holds, and the measurement to minimize or maximize has a value."""
    @property
    def ending(self) -> Literal["met", "settled", "exhausted", "limit", "interrupted"]:
        """Why the search ended: 'met', 'settled', 'exhausted' or 'limit'."""
    @property
    def tried(self) -> int:
        """How many sets of values were tried."""
    @property
    def simulations(self) -> int:
        """How many simulations that took."""

@final
class Ranking:
    """Which part matters how much."""
    @property
    def passed(self) -> bool:
        """Whether every limit holds as long as nothing changes."""
    @property
    def measurements(self) -> list[Ranked]:
        """Every measurement under every condition where it counts."""
    @property
    def tighten_first(self) -> list[tuple[str, str]]:
        """The tolerance to tighten first for each measurement whose worst case breaks its limit."""
    @property
    def unchanged(self) -> list[str]:
        """The elements without a number that could change."""
    @property
    def assumed(self) -> bool:
        """Whether the sums count tolerances of 1 %, as nobody gave any."""
    @property
    def simulations(self) -> int:
        """How many simulations there were."""

@final
class Ranked:
    """What all tolerances do to a measurement under one condition."""
    @property
    def measurement(self) -> str:
        """The name of the measurement."""
    @property
    def unit(self) -> str:
        """The unit."""
    @property
    def condition(self) -> int:
        """The number of the condition, from 1."""
    @property
    def value(self) -> float | None:
        """The value without any change, or None."""
    @property
    def reason(self) -> str | None:
        """Why there is no value."""
    @property
    def lowest(self) -> float | None:
        """The worst case downwards, or None without a value."""
    @property
    def highest(self) -> float | None:
        """The worst case upwards, or None without a value."""
    @property
    def margin(self) -> float | None:
        """The distance from the worst case to the limit, negative beyond it, or None without one."""
    @property
    def std_dev(self) -> float:
        """The standard deviation of all parts together."""
    @property
    def incomplete(self) -> bool:
        """Whether the sums lack a part, because there was no result with it."""
    @property
    def effects(self) -> list[Effect]:
        """The parts, the largest effect first."""

@final
class Effect:
    """What the tolerance of a part does to a measurement."""
    @property
    def part(self) -> str:
        """The element, the parameter, or what uses a random function, such as 'xu1[vref]'."""
    @property
    def tolerance(self) -> float:
        """The distance to both ends of its tolerance, in the unit of its value."""
    @property
    def origin(self) -> Literal["netlist", "specification", "assumed"]:
        """Who gave the tolerance: 'netlist', 'specification' or 'assumed'."""
    @property
    def up(self) -> float | None:
        """The change of the measurement at the upper end, or None without a result."""
    @property
    def down(self) -> float | None:
        """The change of the measurement at the lower end, or None without a result."""
    @property
    def state(self) -> Literal["linear", "not linear", "lost", "none", "no value"]:
        """How good the numbers are: 'linear', 'not linear', 'lost', 'none' or 'no value'."""
    @property
    def counted(self) -> bool:
        """Whether the sums count it."""
    @property
    def std_dev(self) -> float:
        """What it adds to the standard deviation, by itself."""
    @property
    def share(self) -> float:
        """Its part of the variance, from 0 to 1."""

@final
class FaultReport:
    """What all faults do."""
    @property
    def passed(self) -> bool:
        """Whether every limit and rating holds, without a fault and with each of them."""
    @property
    def nominal(self) -> Fault:
        """The circuit without a fault."""
    @property
    def faults(self) -> list[Fault]:
        """The faults, the worst one first."""
    @property
    def unnoticed(self) -> list[Fault]:
        """The faults with results that no limit notices."""
    @property
    def left_out(self) -> list[str]:
        """The parts that did not fail, by rule or by name."""
    @property
    def without_drift(self) -> list[str]:
        """The parts that failed but did not drift, as their value is no number."""
    @property
    def has_ratings(self) -> bool:
        """Whether the netlist has .ratings, so that devices were compared with them."""
    @property
    def simulations(self) -> int:
        """How many simulations there were."""

@final
class Fault:
    """A fault of one part, and what it does."""
    @property
    def part(self) -> str:
        """The element, or nothing for the circuit without a fault."""
    @property
    def fault(self) -> str:
        """What is wrong, such as 'open', 'd-s short' or '+20 %'."""
    @property
    def result(self) -> Literal["missed", "overload", "not known", "pass"]:
        """What came out: 'missed', 'overload', 'not known' or 'pass'."""
    @property
    def beyond(self) -> float:
        """The largest distance beyond a limit or a rating, as a part of it. Infinite for a limit
        without a value.
        """
    @property
    def missed(self) -> list[tuple[str, int, float | None]]:
        """The missed limits: the measurement, the worst condition from 1, and the value or None."""
    @property
    def overloads(self) -> list[tuple[str, str, int, float, float]]:
        """The ratings exceeded: device, rating, condition, and the use and what is allowed in percent."""
    @property
    def not_known(self) -> list[tuple[int, str]]:
        """The conditions without results that mean anything, with the reasons."""

@final
class Limit:
    """A limit and what was found."""
    @property
    def measurement(self) -> str:
        """The name of the measurement."""
    @property
    def line(self) -> int:
        """The line of the specification."""
    @property
    def min(self) -> float | None:
        """The least value, if there is one."""
    @property
    def max(self) -> float | None:
        """The largest value, if there is one."""
    @property
    def unit(self) -> str:
        """The unit."""
    @property
    def status(self) -> _Status | None:
        """'pass', 'missed' or 'undecided', or None if no condition that was run has this limit."""
    @property
    def yield_(self) -> Yield | None:
        """The yield if this were the only limit."""
    @property
    def worst(self) -> Worst | None:
        """The worst result of all."""
    @property
    def conditions(self) -> list[Spread]:
        """The results under each condition where the limit applies."""

@final
class Spread:
    """The results of a limit under one condition."""
    @property
    def condition(self) -> int:
        """The number of the condition."""
    @property
    def points(self) -> int:
        """How many points were simulated."""
    @property
    def missed(self) -> int:
        """How many of them are outside the limit or have no value."""
    @property
    def mean(self) -> float | None:
        """The mean of the values."""
    @property
    def std_dev(self) -> float | None:
        """The standard deviation of the values."""
    @property
    def cpk(self) -> float | None:
        """The distance from the mean to the nearest limit in units of three standard deviations. It
        tells the yield only for a normal distribution.
        """
    @property
    def worst(self) -> Worst | None:
        """The worst result."""

@final
class Worst:
    """The worst result of a limit."""
    @property
    def condition(self) -> int:
        """The number of its condition."""
    @property
    def sample(self) -> int | None:
        """The number of its random sample, if there are any."""
    @property
    def value(self) -> float | None:
        """The value, or None if there is none."""
    @property
    def margin(self) -> float | None:
        """How far the value is inside the limit. It is negative outside."""
    @property
    def reason(self) -> str | None:
        """Why there is no value."""

@final
class Yield:
    """The share of good samples."""
    @property
    def good(self) -> int:
        """How many samples are good."""
    @property
    def samples(self) -> int:
        """How many there are."""
    @property
    def share(self) -> float:
        """The first divided by the second. An early stop biases it slightly."""
    @property
    def low(self) -> float:
        """The lower end of the confidence interval."""
    @property
    def high(self) -> float:
        """The upper end of the confidence interval."""
    @property
    def stopped(self) -> Literal["narrow", "missed", "reached"] | None:
        """Why the run ended early: 'narrow', 'missed' or 'reached'."""

@final
class Condition:
    """One combination of a corner and other values."""
    @property
    def number(self) -> int:
        """Its number, from 1."""
    @property
    def corner(self) -> str | None:
        """The name of the corner, if the specification has corners."""
    @property
    def values(self) -> dict[str, float]:
        """The values that differ from the netlist."""

def faults(
    path: _Path,
    *,
    dialect: _Dialect | None = None,
    jobs: int = 0,
    progress: _Progress | None = None,
) -> FaultReport:
    """Let one part fail after the other, and return a FaultReport.

    Every part is opened and shorted, pin by pin, as .faults in the specification file says. This
    helps with a failure modes and effects analysis, but is none. jobs is the number of threads, and
    0 uses every core; the results do not depend on it. progress is called with the part that is
    done, from 0 to 1.

    A mistake in the file or its netlist is a NetlistError. A fault without a solution is no
    exception: its result is 'not known'.
    """

def optimize(
    path: _Path,
    *,
    dialect: _Dialect | None = None,
    simulations: int | None = None,
    seed: int = 1,
    jobs: int = 0,
    progress: _Progress | None = None,
) -> Optimum:
    """Find values that keep the limits in a specification file, and return an Optimum.

    The file names the values that may change with .variable, and perhaps a measurement to
    .minimize or .maximize. The search ends after this number of simulations at the latest. The
    same seed gives the same answer for any number of threads, which is jobs, and 0 uses every core.
    progress is called with the part that is done, from 0 to 1. Most searches end early.

    A mistake in the file or its netlist is a NetlistError. Limits that cannot hold are no
    exception: look at passed. The result may be a local optimum.
    """

def rank(
    path: _Path,
    *,
    dialect: _Dialect | None = None,
    all: bool = False,
    jobs: int = 0,
    progress: _Progress | None = None,
) -> Ranking:
    """Tell which part matters most for the limits in a specification file, and return a Ranking.

    Every part goes to both ends of its tolerance, one at a time. Tolerances come from .tolerance in
    the file and from random functions in the netlist; other parts change by 1 %. all asks for every
    .meas, and not only for those with a limit. jobs is the number of threads, and 0 uses every core;
    the results do not depend on it. progress is called with the part that is done, from 0 to 1.

    A mistake in the file or its netlist is a NetlistError.
    """

def verify(
    path: _Path,
    *,
    dialect: _Dialect | None = None,
    condition: int | None = None,
    sample: int | None = None,
    seed: int | None = None,
    jobs: int = 0,
    progress: _Progress | None = None,
) -> Report:
    """Check the limits in a specification file, and return a Report.

    The file names a netlist, measurements with their limits, corners, other values and random
    samples. condition and sample run only the condition or the sample with this number, from 1.
    seed takes the place of that in the file. jobs is the number of threads, and 0 uses every core;
    the results do not depend on it. progress is called with the part that is done, from 0 to 1.

    A mistake in the file or its netlist is a NetlistError. A missed limit, or a point that does
    not converge, is no exception: look at passed.
    """
