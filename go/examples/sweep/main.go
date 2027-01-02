// The power in a load, for many loads at once.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
`

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		return err
	}
	defer circuit.Close()

	var loads []float64
	for load := 10.0; load <= 100; load += 10 {
		loads = append(loads, load)
	}
	// This uses all cores. RunOptions.Jobs sets another number of threads.
	results, err := circuit.Sweep(ctx, []ohmic.Axis{
		{Name: "load", Values: loads},
		{Name: "supply", Values: []float64{5, 10}},
	}, "", nil)
	defer results.Close()
	if err != nil {
		return err
	}

	most, best := 0.0, map[string]float64{}
	for index := range results.Len() {
		point, err := results.Point(index)
		if err != nil {
			return err
		}
		op, err := point.Analysis("op")
		if err != nil {
			return err
		}
		power, err := op.Measurement("power")
		if err != nil {
			return err
		}
		if power > most {
			most, best = power, point.Values
		}
	}
	fmt.Printf("%d points, most power %.3f W with %v\n", results.Len(), most, best)
	return nil
}
