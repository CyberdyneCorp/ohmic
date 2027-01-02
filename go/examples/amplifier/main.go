// The gain of an amplifier for three resistors.
package main

import (
	"context"
	"fmt"
	"log"
	"math/cmplx"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

const netlist = `An amplifier with one transistor
.param re=1k
VCC vcc 0 12
V1  in  0 dc 0 ac 1
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 {re}
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
.op
.ac dec 20 10 100meg
`

// must ends the program after an error, which is good enough for a short one.
func must[T any](value T, err error) T {
	if err != nil {
		log.Fatal(err)
	}
	return value
}

func main() {
	ctx := context.Background()
	circuit := must(ohmic.Parse(ctx, netlist, nil))
	defer circuit.Close()
	axes := []ohmic.Axis{{Name: "re", Values: []float64{500, 1000, 2000}}}
	results := must(circuit.Sweep(ctx, axes, "", nil))
	defer results.Close()
	for index := range results.Len() {
		point := must(results.Point(index))
		level := must(must(point.Analysis("op")).Value("v(c)"))
		gain := 0.0
		for _, output := range must(must(point.Analysis("ac")).Complex("v(c)")) {
			gain = max(gain, cmplx.Abs(output))
		}
		fmt.Printf("collector at %.2f V, gain %.0f\n", level, gain)
	}
}
