package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"unsafe"
)

// Input is a layout in GDSII or OASIS, which may be compressed with gzip, or a netlist.
type Input struct {
	// Path is the file. With Data it is only the name in messages, in whose folder a netlist looks for included
	// files.
	Path string
	// Data is what would be in the file. Nil reads the file.
	Data []byte
	// Cell is the cell or subcircuit to look at. Without it, it is the main circuit, or the only cell that no other
	// one uses.
	Cell string
}

// LayoutOptions say how layouts are read and compared. Nil is good for two netlists.
type LayoutOptions struct {
	// Process is "sky130", "gf180mcu", "sg13g2", or a file that says what the layers are. A layout needs it.
	Process string
	// Joined are nets of a layout whose pieces will be connected outside the cell, such as supplies.
	Joined []string
	// Choices are what the layers do not tell, each written as "mim=1p0".
	Choices []string
	// Rules are files that say what devices are and how to compare them. Later rules win, and those in RulesText are
	// the last.
	Rules     []string
	RulesText string
	// Dialect is the program that both netlists were written for, as in [LoadOptions].
	Dialect string
	// Flat compares every device of the whole circuit, also in cells that both netlists repeat. The verdict is the
	// same without it, and comes sooner.
	Flat bool
	// Libraries are files with the cells that the schematic uses, in SPICE, or in Verilog for a netlist in Verilog.
	Libraries []string
	// BlackBoxes are cells whose inside is not read, by name, such as "sg13g2_IOPad*". The texts of such a cell in a
	// layout are its pins, and only these are compared.
	BlackBoxes []string
	// Progress gets the part that is done, which counts steps: reading, finding the devices, comparing.
	Progress func(done float64)
}

// ExtractedDevice is a device of a layout.
type ExtractedDevice struct {
	Model string
	// Nets are those at the pins.
	Nets  []string
	Sizes map[string]float64
}

// Extraction is the circuit of a layout.
type Extraction struct {
	Cell string
	// Netlist is all of it, as "ohmic extract" writes it.
	Netlist string
	Nets    []string
	// Pins are the nets that have a label.
	Pins []string
	// Devices can be black boxes, with the name of the cell as the model and the nets at its pins.
	Devices []ExtractedDevice
	// NotChecked is what was not read, such as the inside of a black box.
	NotChecked []string
	// Warnings are what there is to know about the layout.
	Warnings []Message
}

// Match says whether two circuits are the same.
type Match int

// The verdicts of a comparison.
const (
	Matches    Match = C.OHMIC_MATCH
	Mismatches Match = C.OHMIC_MISMATCH
	// MatchUndecided says that too much looks alike. This counts as a mismatch.
	MatchUndecided Match = C.OHMIC_MATCH_UNDECIDED
)

func (m Match) String() string {
	return name(map[Match]string{Matches: "match", Mismatches: "mismatch", MatchUndecided: "undecided"}, m)
}

// In the next structs, the first element of an array with two is about the layout and the second about the schematic.

// DeviceClass has all devices with one model.
type DeviceClass struct {
	Name string
	// Kind is such as "transistor" or "cell".
	Kind string
	// Drawn is how many there are in the netlists, and Devices how many after those in parallel and in series were
	// joined. LeftOut is how many a rule has left out.
	Drawn, Devices, LeftOut [2]int
	// Compared and NotCompared are the names of sizes.
	Compared, NotCompared []string
	// OnlyPins says that this is a subcircuit with a definition whose inside was not compared.
	OnlyPins bool
}

// SizeDifference is a size that differs.
type SizeDifference struct {
	Devices [2]string
	Size    string
	// A size is a number, or NaN and a text. Without either it is not given.
	Numbers [2]float64
	Texts   [2]string
}

// PinDifference is a pin of the cell that is at another net, or connected only on one side, where the other is empty.
type PinDifference struct {
	Pin  string
	Nets [2]string
}

// WrongNet is a net that is several on the other side.
type WrongNet struct {
	Net   string
	Parts []string
}

// WrongPin is about two devices that are the same, but for a pin at another net.
type WrongPin struct {
	Devices [2]string
	Pin     string
	Nets    [2]string
}

// LonelyDevice has no partner on the other side.
type LonelyDevice struct {
	Name, Model string
	// Joined is how many devices of the netlist were joined into it.
	Joined int
	// Pins are the names of its pins, and Nets the net at each.
	Pins, Nets []string
}

// RepeatedCell was compared once for all its calls.
type RepeatedCell struct {
	Name  string
	Calls [2]int
}

// Comparison is how a layout differs from its schematic. After a mismatch the lists have the most likely reasons: one
// mistake can have several explanations.
type Comparison struct {
	// JSON is the document that "ohmic lvs --json" writes.
	JSON    string
	Verdict Match
	// Warnings can hide a mistake, such as a device that is not connected: read them, also after a match.
	// "ohmic lvs --strict" refuses a comparison that has any.
	Warnings []Message
	// Extraction is the circuit of the layout, or nil if it was a netlist.
	Extraction *Extraction
	// Cells are empty for a main circuit.
	Cells [2]string
	// Nets is how many there are.
	Nets [2]int
	// NamedNets is how many had to be the same by name. With 0, no name of a pin was compared.
	NamedNets int
	Classes   []DeviceClass
	Sizes     []SizeDifference
	Pins      []PinDifference
	// Shorts are nets of the layout that are several in the schematic, and Opens the other way round.
	Shorts, Opens     []WrongNet
	WrongPins         []WrongPin
	LonelyInLayout    []LonelyDevice
	LonelyInSchematic []LonelyDevice
	// ComparedOnce are the cells that were compared once for all their calls.
	ComparedOnce []RepeatedCell
	// NotChecked is what the verdict does not cover, such as the inside of a cell of which only the pins were
	// compared. Read it after a match.
	NotChecked []string
}

// Compare compares a layout with its schematic, as "ohmic lvs" does. layout is a layout, or a netlist that a program
// extracted from one, and schematic a netlist in SPICE or Verilog, or a schematic of KiCad. Options may be nil for
// netlists.
//
// A mismatch is no error: look at Verdict. If nothing could be compared, the error wraps [ErrNetlist], and its
// Messages say why.
//
// The end of the context takes effect before the next step: finding the devices of a large layout, or comparing it,
// is not interrupted.
func Compare(ctx context.Context, layout, schematic Input, options *LayoutOptions) (*Comparison, error) {
	return examine(ctx, options, newComparison, func(
		a *arena, options *C.ohmic_layout_options, found **C.ohmic_comparison, messages **C.ohmic_messages,
	) func() C.ohmic_status {
		first, second := layout.convert(a), schematic.convert(a)
		return func() C.ohmic_status { return C.ohmic_compare(first, second, options, found, messages) }
	})
}

// Extract finds the circuit of a layout, as "ohmic extract" does. The rest is as for [Compare]. Rules, libraries, a
// dialect and Flat are an error here.
func Extract(ctx context.Context, layout Input, options *LayoutOptions) (*Extraction, error) {
	return examine(ctx, options, newExtractionOf, func(
		a *arena, options *C.ohmic_layout_options, found **C.ohmic_extraction, messages **C.ohmic_messages,
	) func() C.ohmic_status {
		given := layout.convert(a)
		return func() C.ohmic_status { return C.ohmic_extract(given, options, found, messages) }
	})
}

// examine runs one of the two. read copies what was found and frees it.
func examine[H comparable, T any](
	ctx context.Context, options *LayoutOptions,
	read func(H, []Message) (*T, error),
	prepare func(*arena, *C.ohmic_layout_options, *H, **C.ohmic_messages) func() C.ohmic_status,
) (*T, error) {
	if err := checkLibrary(); err != nil {
		return nil, err
	}
	if options == nil {
		options = &LayoutOptions{}
	}
	w, err := newWatch(ctx, progressOnly(options.Progress))
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	found := new(H)
	var list *C.ohmic_messages
	do := prepare(&a, options.convert(&a, w), found, &list)
	if a.err != nil {
		return nil, a.err
	}
	var result *T
	var messages []Message
	var unread error
	err = w.run(do, func() {
		messages, unread = takeMessages(list)
		var none H
		if *found != none {
			var unfound error
			result, unfound = read(*found, messages)
			unread = firstOf(unread, unfound)
		}
	})
	if err != nil {
		return nil, withMessages(err, messages)
	}
	return result, unread
}

func (i *Input) convert(a *arena) *C.ohmic_input {
	given := one[C.ohmic_input](a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.path = a.optional(i.Path)
	given.cell = a.optional(i.Cell)
	if i.Data != nil {
		// At least a byte, as null would read the file.
		data := allocate[byte](a, max(len(i.Data), 1))
		copy(data, i.Data)
		given.data, given.data_size = unsafe.Pointer(&data[0]), C.size_t(len(i.Data))
	}
	return given
}

func (o *LayoutOptions) convert(a *arena, w *watch) *C.ohmic_layout_options {
	given := one[C.ohmic_layout_options](a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.process = a.optional(o.Process)
	given.joined, given.joined_count = a.texts(o.Joined)
	given.choices, given.choice_count = a.texts(o.Choices)
	given.rules, given.rule_count = a.texts(o.Rules)
	given.rules_text = a.optional(o.RulesText)
	given.dialect = a.optional(o.Dialect)
	if o.Flat {
		given.flat = 1
	}
	given.libraries, given.library_count = a.texts(o.Libraries)
	given.black_boxes, given.black_box_count = a.texts(o.BlackBoxes)
	given.progress = w.progress(o.Progress != nil)
	given.user = w.user(a)
	given.stop = w.stop
	return given
}

func newExtractionOf(handle *C.ohmic_extraction, warnings []Message) (*Extraction, error) {
	defer C.ohmic_extraction_free(handle)
	from, err := ask(func() *C.ohmic_extraction_data { return C.ohmic_extraction_data_of(handle) })
	if err != nil {
		return nil, err
	}
	extraction := newExtraction(from)
	extraction.Warnings = warnings
	return &extraction, nil
}

func newExtraction(from *C.ohmic_extraction_data) Extraction {
	return Extraction{
		Cell:       C.GoString(from.cell),
		Netlist:    C.GoString(from.netlist),
		Nets:       goTexts(from.nets, from.net_count),
		Pins:       goTexts(from.pins, from.pin_count),
		Devices:    goRecords(from.devices, from.device_count, newExtractedDevice),
		NotChecked: goTexts(from.not_checked, from.not_checked_count),
	}
}

func newExtractedDevice(from *C.ohmic_extracted_device) ExtractedDevice {
	sizes := make(map[string]float64, int(from.size_count))
	numbers := unsafe.Slice(from.sizes, int(from.size_count))
	for index, name := range goTexts(from.size_names, from.size_count) {
		sizes[name] = float64(numbers[index])
	}
	return ExtractedDevice{
		Model: C.GoString(from.model), Nets: goTexts(from.nets, from.net_count), Sizes: sizes,
	}
}

func newComparison(handle *C.ohmic_comparison, warnings []Message) (*Comparison, error) {
	defer C.ohmic_comparison_free(handle)
	from, err := ask(func() *C.ohmic_comparison_data { return C.ohmic_comparison_data_of(handle) })
	if err != nil {
		return nil, err
	}
	comparison := &Comparison{
		JSON:              C.GoString(from.json),
		Verdict:           Match(from.verdict),
		Warnings:          warnings,
		Extraction:        maybe(from.extraction, newExtraction),
		Cells:             textPair(from.cells),
		Nets:              countPair(from.nets),
		NamedNets:         int(from.named_nets),
		Classes:           goRecords(from.classes, from.class_count, newDeviceClass),
		Sizes:             goRecords(from.sizes, from.size_count, newSizeDifference),
		Pins:              goRecords(from.pins, from.pin_count, newPinDifference),
		Shorts:            goRecords(from.shorts, from.short_count, newWrongNet),
		Opens:             goRecords(from.opens, from.open_count, newWrongNet),
		WrongPins:         goRecords(from.wrong_pins, from.wrong_pin_count, newWrongPin),
		LonelyInLayout:    goRecords(from.lonely_in_layout, from.lonely_in_layout_count, newLonelyDevice),
		LonelyInSchematic: goRecords(from.lonely_in_schematic, from.lonely_in_schematic_count, newLonelyDevice),
		ComparedOnce:      goRecords(from.compared_once, from.compared_once_count, newRepeatedCell),
		NotChecked:        goTexts(from.not_checked, from.not_checked_count),
	}
	return comparison, nil
}

func newRepeatedCell(from *C.ohmic_repeated_cell) RepeatedCell {
	return RepeatedCell{Name: C.GoString(from.name), Calls: countPair(from.calls)}
}

func textPair(from [2]*C.char) [2]string {
	return [2]string{C.GoString(from[0]), C.GoString(from[1])}
}

func countPair(from [2]C.size_t) [2]int {
	return [2]int{int(from[0]), int(from[1])}
}

func newDeviceClass(from *C.ohmic_device_class) DeviceClass {
	return DeviceClass{
		Name:        C.GoString(from.name),
		Kind:        C.GoString(from.kind),
		Drawn:       countPair(from.drawn),
		Devices:     countPair(from.devices),
		LeftOut:     countPair(from.left_out),
		Compared:    goTexts(from.compared, from.compared_count),
		NotCompared: goTexts(from.not_compared, from.not_compared_count),
		OnlyPins:    from.only_pins != 0,
	}
}

func newSizeDifference(from *C.ohmic_size_difference) SizeDifference {
	return SizeDifference{
		Devices: textPair(from.devices),
		Size:    C.GoString(from.size),
		Numbers: [2]float64{float64(from.numbers[0]), float64(from.numbers[1])},
		Texts:   textPair(from.texts),
	}
}

func newPinDifference(from *C.ohmic_pin_difference) PinDifference {
	return PinDifference{Pin: C.GoString(from.pin), Nets: textPair(from.nets)}
}

func newWrongNet(from *C.ohmic_wrong_net) WrongNet {
	return WrongNet{Net: C.GoString(from.net), Parts: goTexts(from.parts, from.part_count)}
}

func newWrongPin(from *C.ohmic_wrong_pin) WrongPin {
	return WrongPin{Devices: textPair(from.devices), Pin: C.GoString(from.pin), Nets: textPair(from.nets)}
}

func newLonelyDevice(from *C.ohmic_lonely_device) LonelyDevice {
	return LonelyDevice{
		Name:   C.GoString(from.name),
		Model:  C.GoString(from.model),
		Joined: int(from.joined),
		Pins:   goTexts(from.pins, from.pin_count),
		Nets:   goTexts(from.nets, from.pin_count),
	}
}
