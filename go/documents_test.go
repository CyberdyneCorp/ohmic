package ohmic

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"reflect"
	"slices"
	"sort"
	"strconv"
	"strings"
	"testing"
)

// These tests write the documents of the program again from the structs of Go, so that no member is forgotten or
// swapped.

type object = map[string]any

// number is null in a document if it is missing.
func number(value float64) any {
	if math.IsNaN(value) || math.IsInf(value, 0) {
		return nil
	}
	return value
}

// word is null if it is empty, and count if it is 0.
func word(text string) any {
	if text == "" {
		return nil
	}
	return text
}

func count[T int | uint64](value T) any {
	if value == 0 {
		return nil
	}
	return float64(value)
}

func list[T any](from []T, convert func(T) any) []any {
	to := make([]any, 0, len(from))
	for _, one := range from {
		to = append(to, convert(one))
	}
	return to
}

func texts(from []string) []any { return list(from, func(one string) any { return one }) }

func optional[T any](from *T, convert func(T) any) any {
	if from == nil {
		return nil
	}
	return convert(*from)
}

func merged(objects ...object) object {
	all := object{}
	for _, one := range objects {
		for name, value := range one {
			all[name] = value
		}
	}
	return all
}

func sameDocument(t *testing.T, found string, expected object) {
	t.Helper()
	var document object
	if err := json.Unmarshal([]byte(found), &document); err != nil {
		t.Fatal(err)
	}
	// These are about the files and not in the structs.
	delete(document, "specification")
	delete(document, "diagnostics")
	// The same kinds of numbers and lists.
	text := must[[]byte](t)(json.Marshal(expected))
	var rewritten object
	if err := json.Unmarshal(text, &rewritten); err != nil {
		t.Fatal(err)
	}
	for _, difference := range differences("", document, rewritten) {
		t.Error(difference)
	}
}

func differences(place string, document, struc any) []string {
	one, isObject := document.(object)
	other, isToo := struc.(object)
	if isObject && isToo {
		names := map[string]bool{}
		for name := range one {
			names[name] = true
		}
		for name := range other {
			names[name] = true
		}
		var found []string
		for name := range names {
			found = append(found, differences(place+"."+name, one[name], other[name])...)
		}
		sort.Strings(found)
		return found[:min(len(found), 20)]
	}
	if reflect.DeepEqual(document, struc) {
		return nil
	}
	first, _ := json.Marshal(document)
	second, _ := json.Marshal(struc)
	return []string{place + ": the document has " + string(first) + "\n and the struct " + string(second)}
}

func conditionsOf(data *SpecificationData) []any {
	index := 0
	return list(data.Conditions, func(one Condition) any {
		index++
		return object{"number": index, "corner": word(one.Corner), "values": one.Values}
	})
}

func limitOf(limit Limit) object {
	return object{
		"measurement": limit.Measurement, "line": limit.Line, "unit": word(limit.Unit),
		"min": number(limit.Min), "max": number(limit.Max), "target": number(limit.Target),
	}
}

func yieldOf(yield Yield) any {
	stopped := any(nil)
	if yield.Stop != AllSamples {
		stopped = yield.Stop.String()
	}
	return object{
		"good": yield.Good, "samples": yield.Samples, "share": yield.Share, "low": yield.Low, "high": yield.High,
		"stopped": stopped,
	}
}

func findingOf(one Finding) any {
	return object{
		"condition": one.Condition, "sample": count(one.Sample), "value": number(one.Value),
		"margin": number(one.Margin), "reason": word(one.Reason),
	}
}

func tallyOf(one Tally) any {
	worst := optional(one.Worst, findingOf)
	if found, isThere := worst.(object); isThere {
		delete(found, "condition")
	}
	return object{
		"condition": one.Condition, "points": one.Points, "missed": one.Missed, "measured": one.Measured,
		"mean": number(one.Mean), "std_dev": number(one.StdDev), "cpk": number(one.Cpk), "worst": worst,
	}
}

func verificationOf(found *Verification) object {
	data := found.Specification
	document := object{
		"title": data.Title, "netlist": data.Netlist, "conditions": conditionsOf(data),
		"status": found.Verdict.String(), "points": found.Points, "failed_points": found.FailedPoints,
		"yield": optional(found.Yield, yieldOf), "confidence": nil, "required_yield": nil, "looks": nil,
		"limits": list(found.Limits, func(one LimitResult) any {
			return merged(limitOf(one.Limit), object{
				"status": one.Verdict.String(), "yield": optional(one.Yield, yieldOf),
				"worst": optional(one.Worst, findingOf), "conditions": list(one.Tallies, tallyOf),
			})
		}),
		"failures": list(found.Failures, func(one Finding) any { return findingOf(one) }),
	}
	if data.Samples > 0 {
		document["confidence"], document["required_yield"] = data.Confidence, number(data.RequiredYield)
		document["looks"] = found.Looks
	}
	if best := found.Optimum; best != nil {
		document["variables"] = list(best.Variables, func(one Variable) any {
			return object{"name": one.Name, "value": one.Value, "min": one.Min, "max": one.Max, "scale": one.Scale}
		})
		document["ending"], document["tried"], document["simulations"] =
			best.Ending.String(), best.Tried, best.Simulations
		document["objective"] = nil
		if best.Objective != "" {
			goal := map[bool]string{true: "maximize", false: "minimize"}[best.IsLargest]
			document["objective"] = object{
				"measurement": best.Objective, "goal": goal, "unit": word(best.ObjectiveUnit),
				"value": number(best.ObjectiveValue), "condition": count(best.ObjectiveCondition),
			}
		}
	}
	return document
}

func specification(t *testing.T, name string) *Specification {
	t.Helper()
	return closing[*Specification](t)(OpenSpecification(t.Context(), repository(t, "examples/"+name), nil))
}

func asProgram(t *testing.T, found string, arguments ...string) {
	t.Helper()
	if expected := printed(t, arguments...); found+"\n" != expected {
		t.Errorf("the program writes another document:\n%.300s\n%.300s", expected, found)
	}
}

func TestVerificationsLikeTheProgram(t *testing.T) {
	for _, name := range []string{"zener_regulator", "filter_tolerances", "amplifier_corners"} {
		name = "specifications/" + name + ".spec"
		found := must[*Verification](t)(specification(t, name).Verify(t.Context(), nil))
		sameDocument(t, found.JSON, verificationOf(found))
		asProgram(t, found.JSON, "verify", "--json", repository(t, "examples/"+name))
	}
}

func TestOptimaLikeTheProgram(t *testing.T) {
	for _, name := range []string{"sallen_key", "amplifier"} {
		name = "optimization/" + name + ".spec"
		found := must[*Verification](t)(specification(t, name).Optimize(t.Context(), nil))
		sameDocument(t, found.JSON, verificationOf(found))
		asProgram(t, found.JSON, "optimize", "--json", repository(t, "examples/"+name))
		if len(found.Optimum.Values()) != len(found.Specification.Variables) {
			t.Errorf("found %v", found.Optimum.Values())
		}
	}
}

func rankingOf(found *Ranking) object {
	data := found.Specification
	return object{
		"title": data.Title, "netlist": data.Netlist, "conditions": conditionsOf(data),
		"status": map[bool]string{true: "pass", false: "missed"}[found.Passed], "simulations": found.Simulations,
		"assumed": found.Assumed, "unchanged": texts(found.Unchanged),
		"parts": list(found.Parts, func(one Part) any {
			return object{
				"name": one.Name, "value": one.Value, "tolerance": one.Tolerance, "std_dev": one.StdDev,
				"origin": one.Origin.String(),
			}
		}),
		"measurements": list(found.Measurements, func(one Ranked) any {
			limit := object{"line": nil, "min": nil, "max": nil}
			if one.Limit != nil {
				limit = limitOf(*one.Limit)
				delete(limit, "target")
			}
			return merged(limit, object{
				"measurement": one.Measurement, "unit": word(one.Unit), "conditions": list(one.Conditions, effectsOf),
				"tighten_first": optional(one.TightenFirst, func(part Part) any { return part.Name }),
			})
		}),
	}
}

func effectsOf(one Effects) any {
	return object{
		"condition": one.Condition, "value": number(one.Value), "reason": word(one.Reason),
		"lowest": number(one.Lowest), "highest": number(one.Highest), "margin": number(one.Margin),
		"std_dev": number(one.StdDev), "error": number(one.Error), "incomplete": one.Incomplete,
		"parts": list(one.Effects, func(one Effect) any {
			reason := one.UpReason
			if reason == "" {
				reason = one.DownReason
			}
			return object{
				"part": one.Part.Name, "up": number(one.Up), "down": number(one.Down), "state": one.State.String(),
				"counted": one.Counted, "std_dev": number(one.StdDev), "share": number(one.Share),
				"reason": word(reason),
			}
		}),
	}
}

func TestRankingsLikeTheProgram(t *testing.T) {
	name := "what_if/regulator.spec"
	found := must[*Ranking](t)(specification(t, name).Rank(t.Context(), nil))
	sameDocument(t, found.JSON, rankingOf(found))
	asProgram(t, found.JSON, "rank", "--json", repository(t, "examples/"+name))
	all := must[*Ranking](t)(specification(t, name).Rank(t.Context(), &RankOptions{All: true}))
	sameDocument(t, all.JSON, rankingOf(all))
	asProgram(t, all.JSON, "rank", "--all", "--json", repository(t, "examples/"+name))
}

func faultOf(one Fault) object {
	missed := func(one MissedLimit) any {
		found := findingOf(one.Finding).(object)
		delete(found, "sample")
		return merged(found, object{"measurement": one.Limit.Measurement, "line": one.Limit.Line})
	}
	return object{
		"part": one.Part, "fault": one.Fault,
		"result": map[bool]string{true: "pass", false: one.Outcome.String()}[one.Outcome == FaultKept],
		"beyond": number(one.Beyond), "limits": list(one.Missed, missed),
		"ratings": list(one.Overloads, func(one Overload) any {
			return object{
				"device": one.Device, "rating": one.Rating, "condition": one.Condition, "use": one.Usage,
				"allowed": one.Allowed,
			}
		}),
		"not_known": list(one.Unknown, func(one Finding) any {
			return object{"condition": one.Condition, "reason": one.Reason}
		}),
	}
}

func TestFaultsLikeTheProgram(t *testing.T) {
	name := "what_if/regulator.spec"
	found := must[*FaultReport](t)(specification(t, name).Faults(t.Context(), nil))
	nominal := faultOf(found.Nominal)
	delete(nominal, "part")
	delete(nominal, "fault")
	var unnoticed []string
	for _, one := range found.Faults {
		if one.Unnoticed {
			unnoticed = append(unnoticed, one.Part+" "+one.Fault)
		}
	}
	data := found.Specification
	sameDocument(t, found.JSON, object{
		"title": data.Title, "netlist": data.Netlist, "conditions": conditionsOf(data),
		"status":      map[bool]string{true: "pass", false: "missed"}[found.Passed],
		"simulations": found.Simulations, "planned": found.Planned, "has_ratings": found.HasRatings,
		"open": found.OpenOhms, "short": found.ShortOhms, "without_fault": nominal,
		"faults":    list(found.Faults, func(one Fault) any { return faultOf(one) }),
		"unnoticed": texts(unnoticed), "left_out": texts(found.LeftOut), "without_drift": texts(found.WithoutDrift),
	})
	asProgram(t, found.JSON, "faults", "--json", repository(t, "examples/"+name))
}

func sides[T any](values [2]T, convert func(T) any) object {
	return object{"layout": convert(values[0]), "schematic": convert(values[1])}
}

func comparisonOf(found *Comparison) object {
	amount := func(one int) any { return one }
	name := func(one string) any { return word(one) }
	net := func(one WrongNet) any { return object{"net": one.Net, "parts": texts(one.Parts)} }
	lonely := func(one LonelyDevice) any {
		return object{"name": one.Name, "class": one.Model, "nets": texts(one.Nets)}
	}
	return object{
		"cells": sides(found.Cells, name), "status": found.Verdict.String(), "nets": sides(found.Nets, amount),
		"named_nets": found.NamedNets,
		"devices": list(found.Classes, func(one DeviceClass) any {
			return object{
				"name": one.Name, "kind": one.Kind, "drawn": sides(one.Drawn, amount),
				"devices": sides(one.Devices, amount), "left_out": sides(one.LeftOut, amount),
				"compared": texts(one.Compared), "not_compared": texts(one.NotCompared), "only_pins": one.OnlyPins,
			}
		}),
		"compared_once": list(found.ComparedOnce, func(one RepeatedCell) any {
			return object{"name": one.Name, "calls": sides(one.Calls, amount)}
		}),
		"not_checked": texts(found.NotChecked),
		"sizes": list(found.Sizes, func(one SizeDifference) any {
			values := object{}
			for side, name := range []string{"layout", "schematic"} {
				values[name] = number(one.Numbers[side])
				if one.Texts[side] != "" {
					values[name] = one.Texts[side]
				}
			}
			return object{"devices": sides(one.Devices, name), "size": one.Size, "values": values}
		}),
		"pins": list(found.Pins, func(one PinDifference) any {
			return object{"pin": one.Pin, "nets": sides(one.Nets, name)}
		}),
		"shorts": list(found.Shorts, net), "opens": list(found.Opens, net),
		"wrong_pins": list(found.WrongPins, func(one WrongPin) any {
			return object{"devices": sides(one.Devices, name), "pin": one.Pin, "nets": sides(one.Nets, name)}
		}),
		"without_partner": object{
			"layout": list(found.LonelyInLayout, lonely), "schematic": list(found.LonelyInSchematic, lonely),
		},
	}
}

func sameComparison(t *testing.T, found *Comparison) {
	t.Helper()
	expected := comparisonOf(found)
	var document object
	if err := json.Unmarshal([]byte(found.JSON), &document); err != nil {
		t.Fatal(err)
	}
	// The names of the files, and the messages, which the next test looks at.
	for _, name := range []string{"files", "messages", "warnings"} {
		delete(document, name)
	}
	sameDocument(t, string(must[[]byte](t)(json.Marshal(document))), expected)
}

func TestLayoutsLikeTheProgram(t *testing.T) {
	layout := repository(t, "examples/lvs/inverter.gds")
	for name, verdict := range map[string]Match{"inverter": Matches, "inverter_open": Mismatches} {
		schematic := repository(t, "examples/lvs/"+name+".spice")
		steps := 0
		options := &LayoutOptions{Process: "sky130", Progress: func(float64) { steps++ }}
		found := must[*Comparison](t)(Compare(t.Context(), Input{Path: layout}, Input{Path: schematic}, options))
		if found.Verdict != verdict || found.Extraction == nil || len(found.Extraction.Devices) != 3 || steps == 0 {
			t.Errorf("found %+v after %d steps", found, steps)
		}
		sameComparison(t, found)
		for _, one := range found.LonelyInSchematic {
			if one.Joined != 1 || strings.Join(one.Pins, " ") != "drain gate source bulk" {
				t.Errorf("found %+v", one)
			}
		}
		asProgram(t, found.JSON, "lvs", "--json", "-p", "sky130", layout, schematic)

		// From memory the result is the same.
		first := Input{Path: layout, Data: must[[]byte](t)(os.ReadFile(layout)), Cell: "inverter"}
		second := Input{Path: schematic, Data: must[[]byte](t)(os.ReadFile(schematic))}
		if again := must[*Comparison](t)(Compare(t.Context(), first, second, options)); again.JSON != found.JSON {
			t.Errorf("found %s", again.JSON)
		}
	}
	extracted := must[*Extraction](t)(Extract(t.Context(), Input{Path: layout}, &LayoutOptions{Process: "sky130"}))
	if written := printed(t, "extract", layout, "-p", "sky130"); written != extracted.Netlist {
		t.Errorf("found %s", extracted.Netlist)
	}
	device := extracted.Devices[0]
	if extracted.Cell != "inverter" || len(extracted.Pins) != 4 || len(extracted.Nets) != 4 ||
		len(device.Nets) != 4 || device.Sizes["w"] <= 0 || !strings.HasPrefix(device.Model, "sky130") {
		t.Errorf("found %+v", extracted)
	}
}

func TestSchematicsInVerilog(t *testing.T) {
	layout, schematic := repository(t, "examples/lvs/inverter.gds"), repository(t, "examples/lvs/inverter.v")
	library, rules := repository(t, "examples/lvs/cells.spice"), repository(t, "examples/lvs/supplies.rules")
	options := &LayoutOptions{Process: "sky130", Libraries: []string{library}, Rules: []string{rules}}
	found := must[*Comparison](t)(Compare(t.Context(), Input{Path: layout}, Input{Path: schematic}, options))
	if found.Verdict != Matches || len(found.Warnings) != 0 || len(found.NotChecked) != 0 {
		t.Errorf("found %+v", found)
	}
	asProgram(t, found.JSON, "lvs", "--json", "-p", "sky130", "-l", library, "-r", rules, layout, schematic)

	boxes := Input{Path: "boxes", Data: []byte("Boxes\n.subckt top a b\nX1 a b box\n.ends\n")}
	options = &LayoutOptions{RulesText: ".device box kind=cell\n"}
	found = must[*Comparison](t)(Compare(t.Context(), boxes, boxes, options))
	if !slices.Equal(found.NotChecked, []string{"the inside of `box`"}) {
		t.Errorf("found %+v", found.NotChecked)
	}
	sameComparison(t, found)
	_, err := Extract(t.Context(), Input{Path: layout}, &LayoutOptions{Process: "sky130", Libraries: []string{library}})
	if err == nil || !strings.Contains(err.Error(), "libraries") {
		t.Errorf("found %v", err)
	}
}

func TestBlackBoxes(t *testing.T) {
	layout, schematic := repository(t, "examples/lvs/pads.gds"), repository(t, "examples/lvs/pads.spice")
	options := &LayoutOptions{Process: "sky130", BlackBoxes: []string{"esd_*"}}
	found := must[*Comparison](t)(Compare(t.Context(), Input{Path: layout}, Input{Path: schematic}, options))
	gaps := []string{"the inside of `esd_pad`"}
	if found.Verdict != Matches || !slices.Equal(found.NotChecked, gaps) ||
		!slices.Equal(found.Extraction.NotChecked, gaps) {
		t.Errorf("found %+v", found)
	}
	sameComparison(t, found)
	asProgram(t, found.JSON, "lvs", "--json", "-p", "sky130", "--black-box", "esd_*", layout, schematic)

	extracted := must[*Extraction](t)(Extract(t.Context(), Input{Path: layout}, options))
	if device := extracted.Devices[0]; device.Model != "esd_pad" || len(device.Nets) != 4 || len(device.Sizes) != 0 {
		t.Errorf("found %+v", device)
	}
	options.BlackBoxes = []string{"pad"}
	if _, err := Extract(t.Context(), Input{Path: layout}, options); err == nil {
		t.Error("a name that fits no cell was taken")
	}
}

func TestAllSortsOfDifferences(t *testing.T) {
	const cell = "A cell\n.subckt top a b c d\n"
	seen := object{}
	for _, one := range []struct{ layout, schematic string }{
		{"R1 a b 1k\nR2 c d 2k\nC1 a d 1p\n", "R1 a b 1k\nR2 c d 3k\nC1 a d 1p\n"},
		{"R1 a x 1k\nC1 x b 1p\nR2 x c 2k\nC2 x d 2p\n", "R1 a x 1k\nC1 x b 1p\nR2 y c 2k\nC2 y d 2p\n"},
		{"R1 a x 1k\nC1 x b 1p\nR2 y c 2k\nC2 y d 2p\n", "R1 a x 1k\nC1 x b 1p\nR2 x c 2k\nC2 x d 2p\n"},
		{"M1 a b c d n w=1u l=1u\nR1 a b 1k\nC1 c d 1p\n", "M1 a b d d n w=1u l=1u\nR1 a b 1k\nC1 c d 1p\n"},
		{"R1 a b 1k\nL1 c d 1u\nC1 a c 1p\n", "R1 a b 1k\nL1 c d 1u\nD1 a c d\n"},
		{"X1 a b box kind=\"fast\"\nR1 c d 1k\n", "X1 a b box kind=\"slow\"\nR1 c d 1k\n"},
		{"R1 a b 1k\nC1 b c 1p\nL1 c d 1u\n", "R1 b a 1k\nC1 b d 1p\nL1 c d 1u\n"},
	} {
		input := func(name, text string) Input { return Input{Path: name, Data: []byte(cell + text + ".ends\n")} }
		found, err := Compare(t.Context(), input("layout.sp", one.layout), input("schematic.sp", one.schematic),
			&LayoutOptions{RulesText: ".device box kind=cell\n"})
		if err != nil {
			t.Logf("nothing was compared: %v", err)
			continue
		}
		if found.Verdict == Matches || found.Extraction != nil {
			t.Errorf("found %+v", found)
		}
		sameComparison(t, found)
		for name, count := range map[string]int{
			"sizes": len(found.Sizes), "pins": len(found.Pins), "shorts": len(found.Shorts), "opens": len(found.Opens),
			"wrong pins": len(found.WrongPins), "in the layout": len(found.LonelyInLayout),
			"in the schematic": len(found.LonelyInSchematic), "texts": textSizes(found.Sizes),
		} {
			if count > 0 {
				seen[name] = true
			}
		}
	}
	if len(seen) != 8 {
		t.Errorf("the netlists only show %v", seen)
	}
}

func TestRepeatedCells(t *testing.T) {
	circuit := func(net string) Input {
		var text strings.Builder
		text.WriteString("Cells\n.subckt blk a y v\n")
		last := "a"
		for at := range 10 {
			next := net + strconv.Itoa(at)
			if at == 9 {
				next = "y"
			}
			fmt.Fprintf(&text, "M%d %s %s v v nch w=2u l=1u\n", at, next, last)
			last = next
		}
		text.WriteString(".ends\n.subckt top n0 n20\n")
		for at := range 20 {
			fmt.Fprintf(&text, "X%d n%d n%d 0 blk\n", at, at, at+1)
		}
		text.WriteString(".ends\n")
		return Input{Path: net + ".spice", Data: []byte(text.String())}
	}
	for _, flat := range []bool{false, true} {
		found := must[*Comparison](t)(Compare(t.Context(), circuit("z"), circuit("m"), &LayoutOptions{Flat: flat}))
		sameComparison(t, found)
		expected := []RepeatedCell{{"blk", [2]int{20, 20}}}
		if flat {
			expected = nil
		}
		if found.Verdict != Matches || found.Classes[0].Devices[0] != 200 || !slices.Equal(found.ComparedOnce, expected) {
			t.Errorf("found %+v", found)
		}
	}
}

func textSizes(sizes []SizeDifference) int {
	found := 0
	for _, one := range sizes {
		if one.Texts[0] != "" && one.Texts[1] != "" && one.Texts[0] != one.Texts[1] {
			found++
		}
	}
	return found
}

func TestMistakesInLayouts(t *testing.T) {
	// No bytes are something else than no data, which would read the file.
	_, err := Compare(t.Context(), Input{Path: "a", Data: []byte{}}, Input{Path: "b", Data: []byte("x")}, nil)
	if err == nil || !strings.Contains(err.Error(), "the file is empty") {
		t.Errorf("found %v", err)
	}
	_, err = Compare(t.Context(), Input{Path: "a", Data: []byte("T\nR1 a\n")}, Input{Path: "b", Data: []byte("T\n")}, nil)
	if failure := isKind(t, err, ErrNetlist); len(failure.Messages) == 0 {
		t.Errorf("found %v", failure)
	}
	_, err = Extract(t.Context(), Input{}, nil)
	isKind(t, err, ErrArgument)
}
