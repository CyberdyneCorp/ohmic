// A mistake in a netlist, a circuit without an answer, and a run that takes too long.
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"time"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const mistake = `A netlist with a mistake
V1 in  0   5
R1 in  out 1k5
R2 out 0   1k
`

const conflict = `Two sources disagree about one node
V1 a 0 1
V2 a 0 2
R1 a 0 1k
.op
`

const endless = `Ten seconds in steps of a nanosecond
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
`

func main() {
	_, err := ohmic.Parse(context.Background(), mistake, nil)
	var failure *ohmic.Error
	if errors.As(err, &failure) {
		for _, message := range failure.Messages {
			fmt.Printf("line %d, column %d: %s\n", message.Line, message.Column, message.Text)
			fmt.Println("help:", message.Help)
		}
	}

	_, err = simulate(context.Background(), conflict)
	fmt.Println(errors.Is(err, ohmic.ErrSimulation), err)

	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	rows, err := simulate(ctx, endless)
	fmt.Println(errors.Is(err, ohmic.ErrStopped), errors.Is(err, context.DeadlineExceeded))
	fmt.Println("there are rows:", rows > 0)
}

// simulate counts the rows, also those before a failure.
func simulate(ctx context.Context, netlist string) (rows int, err error) {
	circuit, err := ohmic.Parse(ctx, netlist, nil)
	if err != nil {
		log.Fatal(err)
	}
	defer circuit.Close()
	results, err := circuit.Run(ctx, "", nil)
	// With these two errors there are results all the same. Closing nil does nothing.
	defer results.Close()
	if results == nil {
		return 0, err
	}
	point, failed := results.Point(0)
	if failed != nil {
		log.Fatal(failed)
	}
	analyses, failed := point.Analyses()
	if failed != nil {
		log.Fatal(failed)
	}
	for _, analysis := range analyses {
		tables, failed := analysis.Tables()
		if failed != nil {
			log.Fatal(failed)
		}
		for _, table := range tables {
			rows += table.Rows
		}
	}
	return rows, err
}
