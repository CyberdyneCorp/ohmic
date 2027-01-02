package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"maps"
	"slices"
	"unsafe"
)

// Circuit is a netlist that was read. It never changes.
type Circuit struct {
	owned    *owned[*C.ohmic_circuit]
	title    string
	dialect  string
	analyses []string
	warnings []Message
}

// LoadOptions say how a netlist is read. The zero value and nil are good for most.
type LoadOptions struct {
	// Path is only for a text: its name in messages, in whose folder included files are looked for. A name that
	// ends with .kicad_sch says that the text is a schematic of KiCad.
	Path string
	// Dialect is "ngspice", "hspice", "pspice" or "ltspice". Without it the netlist decides.
	Dialect string
	// Parameters are values in place of those of .param statements. "temper" is the temperature in degrees Celsius.
	Parameters map[string]float64
}

// Parse reads a netlist from a text, whose first line is the title. Options may be nil.
//
// Mistakes give an [*Error] with a [Message] for each.
func Parse(ctx context.Context, netlist string, options *LoadOptions) (*Circuit, error) {
	return load(ctx, netlist, options, func(
		text *C.char, options *C.ohmic_load_options, circuit **C.ohmic_circuit, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_circuit_from_text(text, options, circuit, messages)
	})
}

// Open reads a file: a netlist, or a schematic of KiCad (.kicad_sch) with its sheets. Options may be nil.
func Open(ctx context.Context, path string, options *LoadOptions) (*Circuit, error) {
	return load(ctx, path, options, func(
		path *C.char, options *C.ohmic_load_options, circuit **C.ohmic_circuit, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_circuit_from_file(path, options, circuit, messages)
	})
}

type loadFunction func(*C.char, *C.ohmic_load_options, **C.ohmic_circuit, **C.ohmic_messages) C.ohmic_status

func load(ctx context.Context, source string, options *LoadOptions, from loadFunction) (*Circuit, error) {
	if err := checkLibrary(); err != nil {
		return nil, err
	}
	if options == nil {
		options = &LoadOptions{}
	}
	w, err := newWatch(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	text := a.text(source)
	given := one[C.ohmic_load_options](&a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.path = a.optional(options.Path)
	given.dialect = a.optional(options.Dialect)
	given.parameters, given.parameter_count = a.values(options.Parameters)
	given.stop = w.stop
	if a.err != nil {
		return nil, a.err
	}
	return newCircuit(w, func(circuit **C.ohmic_circuit, messages **C.ohmic_messages) C.ohmic_status {
		return from(text, given, circuit, messages)
	})
}

// values are in the order of their names, so that two runs of a program do the same.
func (a *arena) values(values map[string]float64) (*C.ohmic_value, C.size_t) {
	return array(a, slices.Sorted(maps.Keys(values)), func(name string) C.ohmic_value {
		return C.ohmic_value{name: a.text(name), value: C.double(values[name])}
	})
}

// newCircuit calls a function that makes a circuit, and keeps what it says.
func newCircuit(
	w *watch, load func(**C.ohmic_circuit, **C.ohmic_messages) C.ohmic_status,
) (*Circuit, error) {
	var handle *C.ohmic_circuit
	var list *C.ohmic_messages
	var messages []Message
	var unread error
	err := w.run(
		func() C.ohmic_status { return load(&handle, &list) },
		func() { messages, unread = takeMessages(list) },
	)
	if err != nil {
		return nil, withMessages(err, messages)
	}
	circuit := &Circuit{
		owned:    own(handle, func(handle *C.ohmic_circuit) { C.ohmic_circuit_free(handle) }),
		warnings: messages,
	}
	if unread == nil {
		unread = circuit.describe(handle)
	}
	if unread != nil {
		circuit.Close()
		return nil, unread
	}
	return circuit, nil
}

// withMessages adds what was said about a netlist to its error.
func withMessages(err error, messages []Message) error {
	if failure, isOurs := err.(*Error); isOurs {
		failure.Messages = messages
	}
	return err
}

func (c *Circuit) describe(handle *C.ohmic_circuit) (err error) {
	if c.title, err = askText(func() *C.char { return C.ohmic_circuit_title(handle) }); err != nil {
		return err
	}
	if c.dialect, err = askText(func() *C.char { return C.ohmic_circuit_dialect(handle) }); err != nil {
		return err
	}
	c.analyses, err = askAll(
		func() C.size_t { return C.ohmic_circuit_analysis_count(handle) },
		func(index C.size_t) (string, error) {
			return askText(func() *C.char { return C.ohmic_circuit_analysis_name(handle, index) })
		},
	)
	return err
}

// Close frees the circuit. Its results stay valid, and runs that have begun go on.
func (c *Circuit) Close() error {
	if c != nil {
		c.owned.close()
	}
	return nil
}

// Title is the first line of the netlist.
func (c *Circuit) Title() string { return c.title }

// Dialect is the program whose language the netlist is read in, such as "ngspice".
func (c *Circuit) Dialect() string { return c.dialect }

// Analyses are the names of those that the netlist asks for, such as "tran".
func (c *Circuit) Analyses() []string { return slices.Clone(c.analyses) }

// Warnings are what there is to know about the netlist.
func (c *Circuit) Warnings() []Message { return slices.Clone(c.warnings) }

// Parameters are the values of all .param statements, and "temper".
func (c *Circuit) Parameters() (map[string]float64, error) {
	values := map[string]float64{}
	err := c.owned.read(func(handle *C.ohmic_circuit) error {
		count, err := ask(func() C.size_t { return C.ohmic_circuit_parameter_count(handle) })
		if err != nil {
			return err
		}
		return readValues(values, count, func(index C.size_t, name **C.char, value *C.double) C.ohmic_status {
			return C.ohmic_circuit_parameter(handle, index, name, value)
		})
	})
	return values, err
}

// readValues fills a map from a list of names and numbers in the library.
func readValues(
	into map[string]float64, count C.size_t, get func(C.size_t, **C.char, *C.double) C.ohmic_status,
) error {
	for index := range count {
		var name *C.char
		var value C.double
		if err := call(func() C.ohmic_status { return get(index, &name, &value) }); err != nil {
			return err
		}
		into[C.GoString(name)] = float64(value)
	}
	return nil
}

// WithValues gives this circuit with other values. A name such as "r" is a .param, and everything that is computed
// from it follows. A name such as "r2[r]" or "x1.m1[w]" is a value of one device, which is faster, as nothing is
// compiled again.
func (c *Circuit) WithValues(values map[string]float64) (*Circuit, error) {
	var a arena
	defer a.free()
	given, count := a.values(values)
	return c.change(&a, func(
		handle *C.ohmic_circuit, circuit **C.ohmic_circuit, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_circuit_with_values(handle, given, count, circuit, messages)
	})
}

// WithAnalyses gives this circuit with other analyses, such as ".tran 1u 1m", with one statement on each line. If
// you run the same analyses for many values, do this once first.
func (c *Circuit) WithAnalyses(analyses string) (*Circuit, error) {
	var a arena
	defer a.free()
	given := a.text(analyses)
	return c.change(&a, func(
		handle *C.ohmic_circuit, circuit **C.ohmic_circuit, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_circuit_with_analyses(handle, given, circuit, messages)
	})
}

func (c *Circuit) change(
	a *arena, make func(*C.ohmic_circuit, **C.ohmic_circuit, **C.ohmic_messages) C.ohmic_status,
) (*Circuit, error) {
	if a.err != nil {
		return nil, a.err
	}
	var changed *Circuit
	err := c.owned.work(func(handle *C.ohmic_circuit) (err error) {
		unwatched := &watch{ctx: context.Background()}
		changed, err = newCircuit(unwatched, func(
			circuit **C.ohmic_circuit, messages **C.ohmic_messages,
		) C.ohmic_status {
			return make(handle, circuit, messages)
		})
		return err
	})
	return changed, err
}
