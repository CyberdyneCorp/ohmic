// Compares a layout with two schematics. Run it in the main folder of Ohmic.
package main

import (
	"context"
	"fmt"
	"log"

	ohmic "github.com/CyberdyneCorp/ohmic/go"
)

func main() {
	for _, schematic := range []string{"examples/lvs/inverter.spice", "examples/lvs/inverter_open.spice"} {
		if err := compare(context.Background(), "examples/lvs/inverter.gds", schematic); err != nil {
			log.Fatal(err)
		}
	}
}

func compare(ctx context.Context, layout, schematic string) error {
	found, err := ohmic.Compare(ctx, ohmic.Input{Path: layout}, ohmic.Input{Path: schematic},
		&ohmic.LayoutOptions{Process: "sky130"})
	if err != nil {
		return err
	}
	fmt.Printf("%s: %v\n", schematic, found.Verdict)
	fmt.Printf("  nets: %d in the layout, %d in the schematic\n", found.Nets[0], found.Nets[1])
	for _, device := range found.LonelyInSchematic {
		fmt.Printf("  only in the schematic: %s, a %s\n", device.Name, device.Model)
	}
	// Also after a match: a warning can hide a mistake.
	for _, warning := range found.Warnings {
		fmt.Printf("  %v\n", warning)
	}
	return nil
}
