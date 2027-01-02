package ohmic

// #include "ohmic.h"
import "C"

import "unsafe"

// Copies of the structs that the library gives. Their arrays hold pointers, and null is an empty text or nil.

// goRecords copies an array of pointers to structs.
func goRecords[From, To any](first **From, count C.size_t, convert func(*From) To) []To {
	return goList(first, count, convert)
}

// maybe copies a struct that can be missing.
func maybe[From, To any](from *From, convert func(*From) To) *To {
	if from == nil {
		return nil
	}
	to := convert(from)
	return &to
}

func newSpecificationData(from *C.ohmic_specification_data) *SpecificationData {
	return &SpecificationData{
		Title:         C.GoString(from.title),
		Netlist:       C.GoString(from.netlist),
		Conditions:    goRecords(from.conditions, from.condition_count, newCondition),
		Limits:        goRecords(from.limits, from.limit_count, newLimit),
		Variables:     goRecords(from.variables, from.variable_count, newVariable),
		Samples:       int(from.sample_count),
		Confidence:    float64(from.confidence),
		RequiredYield: float64(from.required_yield),
	}
}

func newCondition(from *C.ohmic_condition) Condition {
	values := map[string]float64{}
	numbers := unsafe.Slice(from.values, int(from.value_count))
	for index, name := range goTexts(from.names, from.value_count) {
		values[name] = float64(numbers[index])
	}
	return Condition{Corner: C.GoString(from.corner), Values: values}
}

func newLimit(from *C.ohmic_limit) Limit {
	return Limit{
		Measurement: C.GoString(from.measurement),
		Unit:        C.GoString(from.unit),
		Line:        int(from.line),
		Min:         float64(from.min),
		Max:         float64(from.max),
		Target:      float64(from.target),
	}
}

func newVariable(from *C.ohmic_variable) Variable {
	return Variable{
		Name:  C.GoString(from.name),
		Min:   float64(from.min),
		Max:   float64(from.max),
		Scale: C.GoString(from.scale),
		Value: float64(from.value),
	}
}

func newYield(from *C.ohmic_yield) Yield {
	return Yield{
		Good:    int(from.good),
		Samples: int(from.samples),
		Share:   float64(from.share),
		Low:     float64(from.low),
		High:    float64(from.high),
		Stop:    YieldStop(from.stop),
	}
}

func newFinding(from *C.ohmic_finding) Finding {
	return Finding{
		Condition: int(from.condition),
		Sample:    uint64(from.sample),
		Value:     float64(from.value),
		Margin:    float64(from.margin),
		Reason:    C.GoString(from.reason),
	}
}

func newTally(from *C.ohmic_tally) Tally {
	return Tally{
		Condition: int(from.condition),
		Points:    int(from.points),
		Missed:    int(from.missed),
		Measured:  int(from.measured),
		Mean:      float64(from.mean),
		StdDev:    float64(from.std_dev),
		Cpk:       float64(from.cpk),
		Worst:     maybe(from.worst, newFinding),
	}
}

func newLimitResult(from *C.ohmic_limit_result) LimitResult {
	return LimitResult{
		Limit:   newLimit(from.limit),
		Verdict: Verdict(from.verdict),
		Yield:   maybe(from.yield, newYield),
		Worst:   maybe(from.worst, newFinding),
		Tallies: goRecords(from.tallies, from.tally_count, newTally),
	}
}

func newOptimum(from *C.ohmic_optimum) Optimum {
	return Optimum{
		Passed:             from.passed != 0,
		Ending:             SearchEnding(from.ending),
		Tried:              int(from.tried),
		Simulations:        int(from.simulations),
		Variables:          goRecords(from.variables, from.variable_count, newVariable),
		Objective:          C.GoString(from.objective),
		ObjectiveUnit:      C.GoString(from.objective_unit),
		IsLargest:          from.is_largest != 0,
		ObjectiveValue:     float64(from.objective_value),
		ObjectiveCondition: int(from.objective_condition),
	}
}

// newVerification copies what was found, and frees it.
func (s *Specification) newVerification(handle *C.ohmic_verification) (*Verification, error) {
	defer C.ohmic_verification_free(handle)
	from, err := ask(func() *C.ohmic_verification_data { return C.ohmic_verification_data_of(handle) })
	if err != nil {
		return nil, err
	}
	warnings, err := readPart(func() *C.ohmic_messages { return C.ohmic_verification_messages(handle) })
	return &Verification{
		Specification: s.data,
		JSON:          C.GoString(from.json),
		Verdict:       Verdict(from.verdict),
		Interrupted:   from.interrupted != 0,
		Points:        int(from.points),
		FailedPoints:  int(from.failed_points),
		Yield:         maybe(from.yield, newYield),
		Looks:         int(from.looks),
		Limits:        goRecords(from.limits, from.limit_count, newLimitResult),
		Failures:      goRecords(from.failures, from.failure_count, newFinding),
		Optimum:       maybe(from.optimum, newOptimum),
		Warnings:      warnings,
	}, err
}

// readPart copies messages that end with something else.
func readPart(get func() *C.ohmic_messages) ([]Message, error) {
	list, err := ask(get)
	if err != nil {
		return nil, err
	}
	return readMessages(list)
}

func newPart(from *C.ohmic_part) Part {
	return Part{
		Name:      C.GoString(from.name),
		Value:     float64(from.value),
		Tolerance: float64(from.tolerance),
		StdDev:    float64(from.std_dev),
		Origin:    Origin(from.origin),
	}
}

func newEffect(from *C.ohmic_effect) Effect {
	return Effect{
		Part:       newPart(from.part),
		Up:         float64(from.up),
		UpReason:   C.GoString(from.up_reason),
		Down:       float64(from.down),
		DownReason: C.GoString(from.down_reason),
		State:      EffectState(from.state),
		Counted:    from.counted != 0,
		StdDev:     float64(from.std_dev),
		Share:      float64(from.share),
	}
}

func newEffects(from *C.ohmic_effects) Effects {
	return Effects{
		Condition:  int(from.condition),
		Value:      float64(from.value),
		Reason:     C.GoString(from.reason),
		Lowest:     float64(from.lowest),
		Highest:    float64(from.highest),
		Margin:     float64(from.margin),
		StdDev:     float64(from.std_dev),
		Error:      float64(from.error),
		Incomplete: from.incomplete != 0,
		Effects:    goRecords(from.effects, from.effect_count, newEffect),
	}
}

func newRanked(from *C.ohmic_ranked) Ranked {
	return Ranked{
		Measurement:  C.GoString(from.measurement),
		Unit:         C.GoString(from.unit),
		Limit:        maybe(from.limit, newLimit),
		TightenFirst: maybe(from.tighten_first, newPart),
		Conditions:   goRecords(from.conditions, from.condition_count, newEffects),
	}
}

// newRanking copies what was found, and frees it.
func (s *Specification) newRanking(handle *C.ohmic_ranking) (*Ranking, error) {
	defer C.ohmic_ranking_free(handle)
	from, err := ask(func() *C.ohmic_ranking_data { return C.ohmic_ranking_data_of(handle) })
	if err != nil {
		return nil, err
	}
	warnings, err := readPart(func() *C.ohmic_messages { return C.ohmic_ranking_messages(handle) })
	return &Ranking{
		Specification: s.data,
		JSON:          C.GoString(from.json),
		Passed:        from.passed != 0,
		Interrupted:   from.interrupted != 0,
		Assumed:       from.assumed != 0,
		Simulations:   int(from.simulations),
		Parts:         goRecords(from.parts, from.part_count, newPart),
		Unchanged:     goTexts(from.unchanged, from.unchanged_count),
		Measurements:  goRecords(from.measurements, from.measurement_count, newRanked),
		Warnings:      warnings,
	}, err
}

func newMissedLimit(from *C.ohmic_missed_limit) MissedLimit {
	return MissedLimit{Limit: newLimit(from.limit), Finding: newFinding(from.finding)}
}

func newOverload(from *C.ohmic_overload) Overload {
	return Overload{
		Device:    C.GoString(from.device),
		Rating:    C.GoString(from.rating),
		Condition: int(from.condition),
		Usage:     float64(from.usage),
		Allowed:   float64(from.allowed),
	}
}

func newFault(from *C.ohmic_fault) Fault {
	return Fault{
		Part:      C.GoString(from.part),
		Fault:     C.GoString(from.fault),
		Outcome:   Outcome(from.outcome),
		Unnoticed: from.unnoticed != 0,
		Beyond:    float64(from.beyond),
		Missed:    goRecords(from.missed, from.missed_count, newMissedLimit),
		Overloads: goRecords(from.overloads, from.overload_count, newOverload),
		Unknown:   goRecords(from.unknown, from.unknown_count, newFinding),
	}
}

// newFaultReport copies what was found, and frees it.
func (s *Specification) newFaultReport(handle *C.ohmic_fault_report) (*FaultReport, error) {
	defer C.ohmic_fault_report_free(handle)
	from, err := ask(func() *C.ohmic_fault_report_data { return C.ohmic_fault_report_data_of(handle) })
	if err != nil {
		return nil, err
	}
	warnings, err := readPart(func() *C.ohmic_messages { return C.ohmic_fault_report_messages(handle) })
	return &FaultReport{
		Specification: s.data,
		JSON:          C.GoString(from.json),
		Passed:        from.passed != 0,
		Interrupted:   from.interrupted != 0,
		HasRatings:    from.has_ratings != 0,
		Planned:       int(from.planned),
		Simulations:   int(from.simulations),
		OpenOhms:      float64(from.open_ohms),
		ShortOhms:     float64(from.short_ohms),
		Nominal:       newFault(from.nominal),
		Faults:        goRecords(from.faults, from.fault_count, newFault),
		LeftOut:       goTexts(from.left_out, from.left_out_count),
		WithoutDrift:  goTexts(from.without_drift, from.without_drift_count),
		Warnings:      warnings,
	}, err
}
