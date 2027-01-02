// Follows an oscillation while it is computed, and ends the run once it has died away.
package main

import (
	"context"
	"fmt"
	"log"
	"math"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

// It would run for 10 s, with a row at least every 10 us.
const netlist = `A tank circuit
L1 a 0 1m ic=0
C1 a 0 1u ic=1
R1 a 0 1k
.tran 10u 10 uic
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

	rows := circuit.Rows(ctx, "", &ohmic.RowsOptions{BlockRows: 100})
	large := 0.0
	for block := range rows.Blocks() {
		voltage := block.Index("v(a)")
		now := 0.0
		for row := range block.Count {
			now = block.At(row, 0)
			if math.Abs(block.At(row, voltage)) > 0.01 {
				large = now
			}
		}
		if now > large+2e-3 {
			// This ends the run.
			break
		}
	}
	results, err := rows.Results()
	defer results.Close()
	if err != nil {
		return err
	}
	fmt.Printf("below 10 mV after about %.0f ms\n", large*1e3)

	// The rows until then are there, as after any other run.
	tran, err := results.Analysis("tran")
	if err != nil {
		return err
	}
	table, err := tran.Table("tran")
	if err != nil {
		return err
	}
	fmt.Println("there are rows:", table.Rows > 0, "- all of them:", table.IsComplete)
	return nil
}
