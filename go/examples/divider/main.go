// The voltage of a divider, and how a capacitor behind it charges.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `A divider with a capacitor
.param r=2k
V1 in  0   9
R1 in  out {r}
R2 out 0   1k
C1 out 0   1u ic=0
.op
.tran 10u 5m uic
.meas tran half when v(out)=1.5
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

	// An empty text runs all analyses of the netlist.
	results, err := circuit.Run(ctx, "", nil)
	defer results.Close()
	if err != nil {
		return err
	}

	op, err := results.Analysis("op")
	if err != nil {
		return err
	}
	level, err := op.Value("v(out)")
	if err != nil {
		return err
	}
	fmt.Printf("%s: %.2f V\n", circuit.Title(), level)

	tran, err := results.Analysis("tran")
	if err != nil {
		return err
	}
	// Both are ordinary slices of float64.
	time, err := tran.Scale()
	if err != nil {
		return err
	}
	output, err := tran.Real("v(out)")
	if err != nil {
		return err
	}
	half, err := tran.Measurement("half")
	if err != nil {
		return err
	}
	last := len(time) - 1
	fmt.Printf("half after %.0f us, %.2f V after %.0f ms\n", half*1e6, output[last], time[last]*1e3)
	return nil
}
