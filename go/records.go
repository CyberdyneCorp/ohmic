package ohmic

// #include "ohmic.h"
import "C"

// The structs of a specification and of what it finds. A number that is missing is NaN.

// Condition is a set of values under which limits are checked.
type Condition struct {
	// Corner is the name of its .corner, or empty.
	Corner string
	// Values are those that differ from the netlist.
	Values map[string]float64
}

// Limit is a .limit.
type Limit struct {
	Measurement string
	// Unit is for people, and may be empty.
	Unit string
	// Line is that in the specification.
	Line int
	// Min, Max and Target are NaN without such a bound.
	Min, Max, Target float64
}

// Variable is a .variable.
type Variable struct {
	Name     string
	Min, Max float64
	// Scale is "linear", "log", or a series such as "E24".
	Scale string
	// Value is what a search has found, and otherwise NaN.
	Value float64
}

// SpecificationData is what a specification asks for.
type SpecificationData struct {
	Title string
	// Netlist is the path of the netlist.
	Netlist string
	// Conditions have the numbers from 1 everywhere else, so that Conditions[0] has the number 1.
	Conditions []Condition
	Limits     []Limit
	Variables  []Variable
	// Samples is the most random samples, or 0 without .samples.
	Samples int
	// Confidence is how sure the interval of the yield is, such as 0.95.
	Confidence float64
	// RequiredYield is NaN if no sample may fail.
	RequiredYield float64
}

// Verdict is what came out for a limit, or for all of them.
type Verdict int

// The verdicts.
const (
	// NotChecked comes if only some conditions were asked for.
	NotChecked Verdict = C.OHMIC_NOT_CHECKED
	Pass       Verdict = C.OHMIC_PASS
	Missed     Verdict = C.OHMIC_MISSED
	// Undecided says that there are too few samples.
	Undecided Verdict = C.OHMIC_UNDECIDED
)

func (v Verdict) String() string {
	return name(map[Verdict]string{
		NotChecked: "not checked", Pass: "pass", Missed: "missed", Undecided: "undecided",
	}, v)
}

// YieldStop is why there are fewer samples than the specification asks for.
type YieldStop int

// The reasons to take fewer samples.
const (
	AllSamples YieldStop = C.OHMIC_ALL_SAMPLES
	// YieldNarrow says that the interval of the yield is narrow enough.
	YieldNarrow YieldStop = C.OHMIC_YIELD_NARROW
	// YieldMissed says that the yield is clearly too low.
	YieldMissed YieldStop = C.OHMIC_YIELD_MISSED
	// YieldReached says that the yield is clearly high enough.
	YieldReached YieldStop = C.OHMIC_YIELD_REACHED
)

func (s YieldStop) String() string {
	return name(map[YieldStop]string{
		AllSamples: "all samples", YieldNarrow: "narrow", YieldMissed: "missed", YieldReached: "reached",
	}, s)
}

// Yield is the share of good samples.
type Yield struct {
	Good, Samples int
	Share         float64
	// Low and High are what the true yield is likely to be.
	Low, High float64
	Stop      YieldStop
}

// Finding is what was measured at one point.
type Finding struct {
	// Condition counts from 1.
	Condition int
	// Sample is 0 without random samples.
	Sample uint64
	// Value is NaN without a value, and then Reason says why.
	Value float64
	// Margin is the distance to the limit, negative beyond it.
	Margin float64
	Reason string
}

// Tally has all results of a limit under one condition.
type Tally struct {
	Condition int
	Points    int
	Missed    int
	// Measured is the number of points with a value. Only these are in Mean and StdDev.
	Measured     int
	Mean, StdDev float64
	// Cpk is the process capability, or NaN.
	Cpk   float64
	Worst *Finding
}

// LimitResult is what came out for one limit.
type LimitResult struct {
	Limit   Limit
	Verdict Verdict
	// Yield is for this limit alone, or nil without random samples.
	Yield *Yield
	Worst *Finding
	// Tallies has one for each condition where the limit applies.
	Tallies []Tally
}

// SearchEnding is why a search ended.
type SearchEnding int

// The endings of a search.
const (
	// SearchMet says that all limits hold, and nothing else was asked for.
	SearchMet SearchEnding = C.OHMIC_SEARCH_MET
	// SearchSettled says that nothing near the best values is better.
	SearchSettled SearchEnding = C.OHMIC_SEARCH_SETTLED
	// SearchExhausted says that every combination was tried.
	SearchExhausted SearchEnding = C.OHMIC_SEARCH_EXHAUSTED
	// SearchLimit says that the simulations were used up.
	SearchLimit       SearchEnding = C.OHMIC_SEARCH_LIMIT
	SearchInterrupted SearchEnding = C.OHMIC_SEARCH_INTERRUPTED
)

func (e SearchEnding) String() string {
	return name(map[SearchEnding]string{
		SearchMet: "met", SearchSettled: "settled", SearchExhausted: "exhausted",
		SearchLimit: "limit", SearchInterrupted: "interrupted",
	}, e)
}

// Optimum is what a search has found.
type Optimum struct {
	// Passed says that every limit holds, and that the measurement to minimize or maximize has a value.
	Passed bool
	Ending SearchEnding
	// Tried is how many sets of values were tried, and Simulations how many simulations that took.
	Tried, Simulations int
	Variables          []Variable
	// Objective is the measurement to minimize or maximize, or empty.
	Objective, ObjectiveUnit string
	// IsLargest says that it was to be maximized.
	IsLargest bool
	// ObjectiveValue is its worst value, and ObjectiveCondition where that is.
	ObjectiveValue     float64
	ObjectiveCondition int
}

// Values are those of the variables, for [LoadOptions] or [Circuit.WithValues].
func (o *Optimum) Values() map[string]float64 {
	values := make(map[string]float64, len(o.Variables))
	for _, variable := range o.Variables {
		values[variable.Name] = variable.Value
	}
	return values
}

// Verification says whether a circuit keeps its limits.
type Verification struct {
	Specification *SpecificationData
	// JSON is the document that "ohmic verify --json" or "ohmic optimize --json" writes.
	JSON string
	// Verdict means that the circuit is good only if it is [Pass].
	Verdict Verdict
	// Interrupted says that the context ended. The rest is about what was finished before.
	Interrupted bool
	// Points is how many were simulated, and FailedPoints how many of them failed as a whole.
	Points, FailedPoints int
	// Yield is nil without random samples.
	Yield *Yield
	// Looks is how often the run may have looked whether it can end early.
	Looks int
	// Limits are in the order of the specification.
	Limits []LimitResult
	// Failures are the first points without any result, with the reasons.
	Failures []Finding
	// Optimum is nil after [Specification.Verify].
	Optimum *Optimum
	// Warnings are about the simulations, each once.
	Warnings []Message
}

// Origin is where a tolerance comes from.
type Origin int

// The origins of tolerances.
const (
	// FromNetlist is a random function in the netlist.
	FromNetlist Origin = C.OHMIC_FROM_NETLIST
	// FromSpecification is a .tolerance.
	FromSpecification Origin = C.OHMIC_FROM_SPECIFICATION
	// FromNowhere says that nobody gave one, so it is 1 %.
	FromNowhere Origin = C.OHMIC_FROM_NOWHERE
)

func (o Origin) String() string {
	return name(map[Origin]string{
		FromNetlist: "netlist", FromSpecification: "specification", FromNowhere: "assumed",
	}, o)
}

// Part is a part of the circuit that can change.
type Part struct {
	Name  string
	Value float64
	// Tolerance is how far it can go in both directions, and StdDev its standard deviation. Both have the unit of
	// the value, so that a resistor of 1000 ohms with 1 % has the tolerance 10.
	Tolerance, StdDev float64
	Origin            Origin
}

// EffectState is what an effect is like.
type EffectState int

// The states of an effect.
const (
	EffectLinear    EffectState = C.OHMIC_EFFECT_LINEAR
	EffectNotLinear EffectState = C.OHMIC_EFFECT_NOT_LINEAR
	// EffectLost is smaller than the error of the simulation.
	EffectLost EffectState = C.OHMIC_EFFECT_LOST
	EffectNone EffectState = C.OHMIC_EFFECT_NONE
	// EffectNoValue says that there is no value with the part changed.
	EffectNoValue EffectState = C.OHMIC_EFFECT_NO_VALUE
)

func (s EffectState) String() string {
	return name(map[EffectState]string{
		EffectLinear: "linear", EffectNotLinear: "not linear", EffectLost: "lost",
		EffectNone: "none", EffectNoValue: "no value",
	}, s)
}

// Effect is what a part does to a measurement.
type Effect struct {
	Part Part
	// Up and Down are the changes with the part at its upper and its lower end, or NaN with the reason.
	Up, Down             float64
	UpReason, DownReason string
	State                EffectState
	// Counted says whether the sums count it.
	Counted bool
	StdDev  float64
	// Share is the part of the variance, from 0 to 1.
	Share float64
}

// Effects are those on a measurement under one condition.
type Effects struct {
	Condition int
	// Value is that without any change. It is NaN without a value, and then Reason says why.
	Value  float64
	Reason string
	// Lowest and Highest are the worst case in both directions.
	Lowest, Highest float64
	// Margin is the distance from the worst case to the limit, negative beyond it, and NaN without a limit.
	Margin float64
	// StdDev is that of all parts together.
	StdDev float64
	// Error is that of the simulation.
	Error float64
	// Incomplete says that the sums lack a part, as there was no result with it.
	Incomplete bool
	// Effects has the largest first.
	Effects []Effect
}

// Ranked is a measurement with what matters for it.
type Ranked struct {
	Measurement, Unit string
	// Limit is nil without one.
	Limit *Limit
	// TightenFirst is the part whose tolerance to tighten first, or nil if the worst case keeps the limit.
	TightenFirst *Part
	Conditions   []Effects
}

// Ranking says which part of a circuit matters how much.
type Ranking struct {
	Specification *SpecificationData
	// JSON is the document that "ohmic rank --json" writes.
	JSON string
	// Passed says that every limit holds as long as nothing changes.
	Passed, Interrupted bool
	// Assumed says that nobody gave tolerances, so that the sums count those of 1 %.
	Assumed     bool
	Simulations int
	Parts       []Part
	// Unchanged are elements without a number that could change.
	Unchanged    []string
	Measurements []Ranked
	// Warnings are about the simulations, each once.
	Warnings []Message
}

// Outcome is what a fault does.
type Outcome int

// The outcomes of a fault.
const (
	// FaultKept says that every limit and every rating holds.
	FaultKept   Outcome = C.OHMIC_FAULT_KEPT
	FaultMissed Outcome = C.OHMIC_FAULT_MISSED
	// FaultOverload says that the limits hold, but a device uses more than its ratings allow.
	FaultOverload Outcome = C.OHMIC_FAULT_OVERLOAD
	// FaultNotKnown says that there are no results that mean anything.
	FaultNotKnown Outcome = C.OHMIC_FAULT_NOT_KNOWN
)

func (o Outcome) String() string {
	return name(map[Outcome]string{
		FaultKept: "kept", FaultMissed: "missed", FaultOverload: "overload", FaultNotKnown: "not known",
	}, o)
}

// MissedLimit is a limit that a fault breaks.
type MissedLimit struct {
	Limit   Limit
	Finding Finding
}

// Overload is a device beyond its ratings.
type Overload struct {
	Device, Rating string
	Condition      int
	// Usage and Allowed are in percent.
	Usage, Allowed float64
}

// Fault is one of a single part.
type Fault struct {
	// Part and Fault are empty for the circuit without a fault. A fault is such as "open", "d-s short" or "+20 %".
	Part, Fault string
	Outcome     Outcome
	// Unnoticed says that there are results and every limit holds, so that no test of these limits finds the fault.
	Unnoticed bool
	// Beyond is the largest distance beyond a limit or a rating, as a part of it. It is infinite for a limit without
	// a value.
	Beyond    float64
	Missed    []MissedLimit
	Overloads []Overload
	// Unknown are the conditions without results, with the reasons.
	Unknown []Finding
}

// FaultReport says what happens if one part fails.
type FaultReport struct {
	Specification *SpecificationData
	// JSON is the document that "ohmic faults --json" writes.
	JSON string
	// Passed says that every limit and rating holds, without a fault and with each of them.
	Passed, Interrupted bool
	// HasRatings says that the netlist has .ratings, so that devices were compared with them.
	HasRatings bool
	// Planned is how many faults there should be, which is more than there are after a stop.
	Planned, Simulations int
	// OpenOhms and ShortOhms are the resistances that stand for an open pin and for a short.
	OpenOhms, ShortOhms float64
	// Nominal is the circuit without a fault.
	Nominal Fault
	// Faults has the worst one first.
	Faults []Fault
	// LeftOut are parts that did not fail, by rule or by name.
	LeftOut []string
	// WithoutDrift are parts whose value is no number.
	WithoutDrift []string
	// Warnings are about the simulations, each once.
	Warnings []Message
}
