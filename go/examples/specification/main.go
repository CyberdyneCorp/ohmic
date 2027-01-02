// Does a regulator keep its limits, which part matters most, and what if one fails? Run it in the main folder of Ohmic.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	specification, err := ohmic.OpenSpecification(ctx, "examples/what_if/regulator.spec", nil)
	if err != nil {
		return err
	}
	defer specification.Close()

	// What is found needs no Close.
	verification, err := specification.Verify(ctx, nil)
	if err != nil {
		return err
	}
	for _, result := range verification.Limits {
		fmt.Printf("%s: %v, at worst %.3g %s under condition %d\n", result.Limit.Measurement, result.Verdict,
			result.Worst.Value, result.Limit.Unit, result.Worst.Condition)
	}

	ranking, err := specification.Rank(ctx, nil)
	if err != nil {
		return err
	}
	level := ranking.Measurements[0]
	// The largest come first.
	for _, effect := range level.Conditions[0].Effects[:3] {
		fmt.Printf("%s moves the %s by %+.0f mV\n", effect.Part.Name, level.Measurement, effect.Up*1e3)
	}
	if level.TightenFirst != nil {
		fmt.Printf("tighten %s first\n", level.TightenFirst.Name)
	}

	report, err := specification.Faults(ctx, nil)
	if err != nil {
		return err
	}
	harmless := 0
	for _, fault := range report.Faults {
		if fault.Outcome == ohmic.FaultKept {
			harmless++
		}
	}
	fmt.Printf("%d of %d faults do no harm\n", harmless, len(report.Faults))
	return nil
}
