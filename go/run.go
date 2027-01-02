package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"unsafe"
)

// RunOptions say how analyses run. The zero value and nil are good for most.
type RunOptions struct {
	// Signals are the names of those to keep, beside the scale. Without any all are kept: .save and .print of the
	// netlist leave none out. A name that no result has gives a warning, and a table with none of the names keeps all.
	Signals []string
	// Jobs is how many threads a sweep uses. 0 means one for each core. Results do not depend on it.
	Jobs int
	// Progress gets the part that is done, from 0 to 1, about 20 times each second, in the goroutine that called.
	// To stop the run from there, cancel its context.
	Progress func(done float64)
}

func (o *RunOptions) convert(a *arena, w *watch) *C.ohmic_run_options {
	given := one[C.ohmic_run_options](a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.signals, given.signal_count = a.texts(o.Signals)
	given.jobs = a.count("the number of jobs", o.Jobs)
	given.progress = w.progress(o.Progress != nil)
	given.user = w.user(a)
	given.stop = w.stop
	return given
}

// Run runs analyses. Options may be nil.
//
// An empty text means all analyses of the netlist. Names such as "tran" choose those of the netlist with this name,
// and "op" works for every netlist. Statements such as ".tran 1u 1m" take the place of those of the netlist, one on
// each line. For a netlist with .step use [Circuit.Sweep].
//
// If an analysis fails, the others still run. Then there is an error that wraps [ErrSimulation], or [ErrStopped]
// after the end of the context, and there are results, too, with all rows up to the failure: close them in both
// cases. Results are nil after other errors, and after a stop that came before the first analysis began.
func (c *Circuit) Run(ctx context.Context, analyses string, options *RunOptions) (*Results, error) {
	return c.run(ctx, analyses, options, nil, func(
		handle *C.ohmic_circuit, analyses *C.char, options *C.ohmic_run_options, results **C.ohmic_results,
	) C.ohmic_status {
		return C.ohmic_circuit_run(handle, analyses, options, results)
	})
}

// Axis is a parameter, or a value of a device, with all its values in a sweep.
type Axis struct {
	Name   string
	Values []float64
}

// Sweep runs analyses for every combination of values, on several threads. The first axis varies fastest. Each
// combination is a point of the results. The .step statements of the netlist multiply the points, except for a
// parameter that is an axis. Without axes they are the sweep.
//
// The rest is as for [Circuit.Run].
func (c *Circuit) Sweep(ctx context.Context, axes []Axis, analyses string, options *RunOptions) (*Results, error) {
	var a arena
	defer a.free()
	given, count := array(&a, axes, func(axis Axis) C.ohmic_axis {
		values, count := a.numbers(axis.Values)
		return C.ohmic_axis{name: a.text(axis.Name), values: values, count: count}
	})
	return c.run(ctx, analyses, options, a.err, func(
		handle *C.ohmic_circuit, analyses *C.char, options *C.ohmic_run_options, results **C.ohmic_results,
	) C.ohmic_status {
		return C.ohmic_circuit_sweep(handle, given, count, analyses, options, results)
	})
}

// SweepPoints does the same for a list of points, such as random ones. Each has a value for each name.
func (c *Circuit) SweepPoints(
	ctx context.Context, names []string, points [][]float64, analyses string, options *RunOptions,
) (*Results, error) {
	var a arena
	defer a.free()
	given, nameCount := a.texts(names)
	flat := make([]float64, 0, len(names)*len(points))
	for index, point := range points {
		if len(point) != len(names) {
			return nil, argumentError("point %d has %d values for %d names", index, len(point), len(names))
		}
		flat = append(flat, point...)
	}
	values, _ := a.numbers(flat)
	return c.run(ctx, analyses, options, a.err, func(
		handle *C.ohmic_circuit, analyses *C.char, options *C.ohmic_run_options, results **C.ohmic_results,
	) C.ohmic_status {
		return C.ohmic_circuit_sweep_points(
			handle, given, nameCount, values, C.size_t(len(points)), analyses, options, results)
	})
}

type runFunction func(*C.ohmic_circuit, *C.char, *C.ohmic_run_options, **C.ohmic_results) C.ohmic_status

func (c *Circuit) run(
	ctx context.Context, analyses string, options *RunOptions, err error, do runFunction,
) (*Results, error) {
	if err != nil {
		return nil, err
	}
	if options == nil {
		options = &RunOptions{}
	}
	w, err := newWatch(ctx, progressOnly(options.Progress))
	if err != nil {
		return nil, err
	}
	defer w.end()
	return c.runWatched(w, analyses, options, do)
}

func (c *Circuit) runWatched(w *watch, analyses string, options *RunOptions, do runFunction) (*Results, error) {
	var a arena
	defer a.free()
	chosen := a.optional(analyses)
	given := options.convert(&a, w)
	if a.err != nil {
		return nil, a.err
	}
	var results *Results
	err := c.owned.work(func(handle *C.ohmic_circuit) error {
		var found *C.ohmic_results
		return w.run(
			func() C.ohmic_status { return do(handle, chosen, given, &found) },
			func() { results = newResults(found) },
		)
	})
	if results == nil {
		return nil, err
	}
	if unread := results.describe(); unread != nil && err == nil {
		err = unread
	}
	return results, err
}
