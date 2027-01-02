// A circuit beside a control loop: the program looks at a capacitor once in a millisecond, and turns its pin on below
// 2.5 V.
package main

import (
	"context"
	"fmt"
	"log"
	"slices"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `A program charges a capacitor
Vpin pin 0   external rser=30
R1   pin out 10k
C1   out 0   1u
R2   out 0   100k
`

// edge is how long the pin takes to change its level.
const edge = 1e-6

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
	// An hour surely suffices.
	live, err := circuit.Live(ctx, ".tran 100u 3600")
	if err != nil {
		return err
	}
	defer live.Close()

	level := 0.0
	var seen []float64
	for millisecond := range 200 {
		now := float64(millisecond) * 1e-3
		output, err := live.Value("v(out)")
		if err != nil {
			return err
		}
		if millisecond > 20 {
			seen = append(seen, output)
		}
		if wanted := control(output); wanted != level {
			err := live.Drive("vpin", ohmic.SourcePoint{Time: now, Value: level},
				ohmic.SourcePoint{Time: now + edge, Value: wanted})
			if err != nil {
				return err
			}
			level = wanted
		}
		if err := live.GoOn(ctx, now+1e-3); err != nil {
			return err
		}
	}
	fmt.Printf("between %.2f V and %.2f V\n", slices.Min(seen), slices.Max(seen))
	return nil
}

// control is the program of the controller: the voltage of its pin for what it measures.
func control(measured float64) float64 {
	if measured < 2.5 {
		return 5
	}
	return 0
}
