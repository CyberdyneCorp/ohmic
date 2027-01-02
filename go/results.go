package ohmic

// #include "ohmic.h"
import "C"

import (
	"slices"
	"unsafe"
)

// Results are what analyses gave, at one point or at many. Close them.
type Results struct {
	owned    *owned[*C.ohmic_results]
	points   int
	warnings []Message
}

// newResults takes a handle, and gives nil for null.
func newResults(handle *C.ohmic_results) *Results {
	if handle == nil {
		return nil
	}
	return &Results{owned: own(handle, func(handle *C.ohmic_results) { C.ohmic_results_free(handle) })}
}

func (r *Results) describe() error {
	return r.owned.read(func(handle *C.ohmic_results) error {
		count, err := ask(func() C.size_t { return C.ohmic_results_point_count(handle) })
		if err != nil {
			return err
		}
		r.points = int(count)
		list, err := ask(func() *C.ohmic_messages { return C.ohmic_results_messages(handle) })
		if err != nil {
			return err
		}
		r.warnings, err = readMessages(list)
		return err
	})
}

// Close frees the results. What was copied from them stays valid. Closing nil does nothing, so that Close can be
// deferred before the error of a run is looked at.
func (r *Results) Close() error {
	if r != nil {
		r.owned.close()
	}
	return nil
}

// Warnings are what there is to know about the results, each once: also why a .meas has no value.
func (r *Results) Warnings() []Message { return slices.Clone(r.warnings) }

// Len is the number of points: 1 after [Circuit.Run], and one for each combination after a sweep.
func (r *Results) Len() int { return r.points }

// Point is what analyses gave for one combination of values.
type Point struct {
	// Values are those that differ from the circuit.
	Values map[string]float64
	// Name is the title of the .alter block that the point belongs to, or empty.
	Name string
	// Err says why nothing could run at this point, or is nil. It wraps [ErrStopped] if the run was stopped before.
	Err error

	results *Results
	index   C.size_t
}

// Point gives one of the points, from 0 to Len()-1.
func (r *Results) Point(index int) (*Point, error) {
	if index < 0 || index >= r.points {
		return nil, argumentError("there is no point %d; there are %d", index, r.points)
	}
	point := &Point{Values: map[string]float64{}, results: r, index: C.size_t(index)}
	err := r.owned.read(func(handle *C.ohmic_results) error {
		count, err := ask(func() C.size_t { return C.ohmic_results_value_count(handle, point.index) })
		if err != nil {
			return err
		}
		err = readValues(point.Values, count, func(
			index C.size_t, name **C.char, value *C.double,
		) C.ohmic_status {
			return C.ohmic_results_value(handle, point.index, index, name, value)
		})
		if err != nil {
			return err
		}
		if point.Name, err = askText(func() *C.char {
			return C.ohmic_results_point_name(handle, point.index)
		}); err != nil {
			return err
		}
		text, err := askText(func() *C.char { return C.ohmic_results_point_error(handle, point.index) })
		point.Err = simulationError(text)
		return err
	})
	if err != nil {
		return nil, err
	}
	return point, nil
}

func simulationError(text string) error {
	switch text {
	case "":
		return nil
	case "cancelled":
		// The library has no status here, only this word for a stop.
		return newError(C.OHMIC_STOPPED, text)
	}
	return newError(C.OHMIC_SIMULATION, text)
}

// Analysis gives the one with a name, such as "tran", at the first point. If there are several, choose by number
// from [Point.Analyses].
func (r *Results) Analysis(name string) (*Analysis, error) {
	return r.analysis(0, name)
}

// Analysis gives the one with a name, such as "tran".
func (p *Point) Analysis(name string) (*Analysis, error) {
	return p.results.analysis(p.index, name)
}

func (r *Results) analysis(point C.size_t, name string) (*Analysis, error) {
	return withText(name, func(name *C.char) (analysis *Analysis, err error) {
		err = r.owned.read(func(handle *C.ohmic_results) error {
			analysis, err = r.newAnalysis(func() *C.ohmic_analysis {
				return C.ohmic_results_analysis_named(handle, point, name)
			})
			return err
		})
		return analysis, err
	})
}

// withText calls a function with a copy of a text for C.
func withText[T any](text string, do func(*C.char) (T, error)) (T, error) {
	var a arena
	defer a.free()
	copied := a.text(text)
	if a.err != nil {
		var none T
		return none, a.err
	}
	return do(copied)
}

// Analyses are all at this point, in the order of the netlist.
func (p *Point) Analyses() (analyses []*Analysis, err error) {
	err = p.results.owned.read(func(handle *C.ohmic_results) error {
		analyses, err = askAll(
			func() C.size_t { return C.ohmic_results_analysis_count(handle, p.index) },
			func(index C.size_t) (*Analysis, error) {
				return p.results.newAnalysis(func() *C.ohmic_analysis {
					return C.ohmic_results_analysis(handle, p.index, index)
				})
			},
		)
		return err
	})
	return analyses, err
}

// Analysis is one analysis at one point. It ends with its [Results].
type Analysis struct {
	// Name is that of the statement, such as "tran".
	Name string
	// Err says why the analysis stopped early, or is nil. It wraps [ErrStopped] after the end of the context or a
	// break, and otherwise [ErrSimulation]. The rows before that are there, but no measurements.
	Err error

	results *Results
	handle  *C.ohmic_analysis
}

// newAnalysis is for functions that hold the results.
func (r *Results) newAnalysis(get func() *C.ohmic_analysis) (*Analysis, error) {
	handle, err := ask(get)
	if err != nil {
		return nil, err
	}
	analysis := &Analysis{results: r, handle: handle}
	if analysis.Name, err = askText(func() *C.char { return C.ohmic_analysis_name(handle) }); err != nil {
		return nil, err
	}
	text, err := askText(func() *C.char { return C.ohmic_analysis_error(handle) })
	analysis.Err = simulationError(text)
	return analysis, err
}

func (a *Analysis) read(look func() error) error {
	return a.results.owned.read(func(*C.ohmic_results) error { return look() })
}

// Tables are all of an analysis. Most have one, and .noise has "noise" and "integrated noise", for example.
func (a *Analysis) Tables() (tables []*Table, err error) {
	err = a.read(func() error {
		tables, err = askAll(
			func() C.size_t { return C.ohmic_analysis_table_count(a.handle) },
			func(index C.size_t) (*Table, error) {
				return a.results.newTable(func() *C.ohmic_table { return C.ohmic_analysis_table(a.handle, index) })
			},
		)
		return err
	})
	return tables, err
}

// Table gives the one with a name, such as "integrated noise".
func (a *Analysis) Table(name string) (*Table, error) {
	return a.table(name, func(name *C.char) *C.ohmic_table { return C.ohmic_analysis_table_named(a.handle, name) })
}

// TableWith gives the one table that has a signal, such as "v(out)".
func (a *Analysis) TableWith(signal string) (*Table, error) {
	return a.table(signal, func(signal *C.char) *C.ohmic_table {
		return C.ohmic_analysis_table_with(a.handle, signal)
	})
}

func (a *Analysis) table(text string, find func(*C.char) *C.ohmic_table) (*Table, error) {
	return withText(text, func(text *C.char) (table *Table, err error) {
		err = a.read(func() error {
			table, err = a.results.newTable(func() *C.ohmic_table { return find(text) })
			return err
		})
		return table, err
	})
}

// handleWith finds the table of a signal without a look at the rest of it. Names such as "@m1[gm]" are in no list, so an
// only table is taken as it is.
func (a *Analysis) handleWith(signal *C.char) (*C.ohmic_table, error) {
	count, err := ask(func() C.size_t { return C.ohmic_analysis_table_count(a.handle) })
	if err != nil {
		return nil, err
	}
	if count == 1 {
		return ask(func() *C.ohmic_table { return C.ohmic_analysis_table(a.handle, 0) })
	}
	return ask(func() *C.ohmic_table { return C.ohmic_analysis_table_with(a.handle, signal) })
}

// Scale is that of the only table. With several, choose one first.
func (a *Analysis) Scale() ([]float64, error) {
	tables, err := a.Tables()
	if err != nil {
		return nil, err
	}
	if len(tables) != 1 {
		return nil, argumentError("`%s` has %d tables; choose one with Table or TableWith", a.Name, len(tables))
	}
	return tables[0].Scale()
}

// Real is [Table.Real] of the only table, or of the one that has the signal.
func (a *Analysis) Real(signal string) ([]float64, error) {
	return withText(signal, func(signal *C.char) (values []float64, err error) {
		err = a.read(func() error {
			table, err := a.handleWith(signal)
			if err != nil {
				return err
			}
			values, err = readReal(table, signal)
			return err
		})
		return values, err
	})
}

// Complex is [Table.Complex] of the only table, or of the one that has the signal.
func (a *Analysis) Complex(signal string) ([]complex128, error) {
	return withText(signal, func(signal *C.char) (values []complex128, err error) {
		err = a.read(func() error {
			table, err := a.handleWith(signal)
			if err != nil {
				return err
			}
			values, err = readComplex(table, signal)
			return err
		})
		return values, err
	})
}

// Value is the number of a signal that has only one, as after .op.
func (a *Analysis) Value(signal string) (float64, error) {
	values, err := a.Real(signal)
	return single(signal, values, err)
}

func single(signal string, values []float64, err error) (float64, error) {
	if err != nil {
		return 0, err
	}
	if len(values) != 1 {
		return 0, argumentError("`%s` has %d values, and not one", signal, len(values))
	}
	return values[0], nil
}

// Measurement is the result of a .meas statement. Without a value there is an error, which wraps [ErrNotFound] and
// says why.
func (a *Analysis) Measurement(name string) (float64, error) {
	return withText(name, func(name *C.char) (float64, error) {
		var value C.double
		err := a.read(func() error {
			return call(func() C.ohmic_status { return C.ohmic_analysis_measurement_named(a.handle, name, &value) })
		})
		return float64(value), err
	})
}

// Measurements are the results of all .meas statements. One without a value is NaN, and [Results.Warnings] say why.
func (a *Analysis) Measurements() (map[string]float64, error) {
	values := map[string]float64{}
	err := a.read(func() error {
		count, err := ask(func() C.size_t { return C.ohmic_analysis_measurement_count(a.handle) })
		if err != nil {
			return err
		}
		return readValues(values, count, func(index C.size_t, name **C.char, value *C.double) C.ohmic_status {
			return C.ohmic_analysis_measurement(a.handle, index, name, value)
		})
	})
	return values, err
}

// Output is what models write, as with $strobe in Verilog-A.
func (a *Analysis) Output() (texts []string, err error) {
	err = a.read(func() error {
		texts, err = askAll(
			func() C.size_t { return C.ohmic_analysis_output_count(a.handle) },
			func(index C.size_t) (string, error) {
				return askText(func() *C.char { return C.ohmic_analysis_output(a.handle, index) })
			},
		)
		return err
	})
	return texts, err
}

// Fourier is the result of a .four statement for one signal.
type Fourier struct {
	Signal string
	// Frequency is that of the fundamental in hertz.
	Frequency float64
	// DC is the mean value.
	DC float64
	// Distortion is the total harmonic distortion in percent, and NaN without a fundamental.
	Distortion float64
	// Frequencies, Magnitudes and Phases are those of the harmonics, from the fundamental up. Phases are in degrees.
	Frequencies, Magnitudes, Phases []float64
}

// Fourier gives the results of .four. One without harmonics is left out, and [Results.Warnings] say why.
func (a *Analysis) Fourier() (all []Fourier, err error) {
	err = a.read(func() error {
		all, err = askAll(func() C.size_t { return C.ohmic_analysis_fourier_count(a.handle) }, a.fourier)
		return err
	})
	return all, err
}

func (a *Analysis) fourier(index C.size_t) (one Fourier, err error) {
	if one.Signal, err = askText(func() *C.char {
		return C.ohmic_analysis_fourier_signal(a.handle, index)
	}); err != nil {
		return one, err
	}
	var frequency, dc, distortion C.double
	if err = call(func() C.ohmic_status {
		return C.ohmic_analysis_fourier(a.handle, index, &frequency, &dc, &distortion)
	}); err != nil {
		return one, err
	}
	one.Frequency, one.DC, one.Distortion = float64(frequency), float64(dc), float64(distortion)
	var frequencies, magnitudes, phases *C.double
	var count C.size_t
	err = call(func() C.ohmic_status {
		return C.ohmic_analysis_fourier_harmonics(a.handle, index, &frequencies, &magnitudes, &phases, &count)
	})
	one.Frequencies = goNumbers(frequencies, count)
	one.Magnitudes = goNumbers(magnitudes, count)
	one.Phases = goNumbers(phases, count)
	return one, err
}

// Table has signals over the same scale. It ends with its [Results].
type Table struct {
	// Name is what the table holds, such as "tran" or "integrated noise".
	Name string
	// Rows is how many values each signal has.
	Rows int
	// IsComplete says that the analysis reached its end.
	IsComplete bool
	// IsComplex says that the signals are complex numbers, as those of .ac.
	IsComplex bool
	// HasScale says that the first signal is what the others depend on. .op has only single values.
	HasScale bool
	// Signals are the names of the signals, the scale first.
	Signals []string

	results *Results
	handle  *C.ohmic_table
}

// newTable is for functions that hold the results.
func (r *Results) newTable(get func() *C.ohmic_table) (*Table, error) {
	handle, err := ask(get)
	if err != nil {
		return nil, err
	}
	// The handle is good, so the next five cannot fail.
	table := &Table{
		Name:       C.GoString(C.ohmic_table_name(handle)),
		Rows:       int(C.ohmic_table_row_count(handle)),
		IsComplete: C.ohmic_table_is_complete(handle) != 0,
		IsComplex:  C.ohmic_table_is_complex(handle) != 0,
		HasScale:   C.ohmic_table_has_scale(handle) != 0,
		results:    r,
		handle:     handle,
	}
	table.Signals, err = askAll(
		func() C.size_t { return C.ohmic_table_signal_count(handle) },
		func(index C.size_t) (string, error) {
			return askText(func() *C.char { return C.ohmic_table_signal_name(handle, index) })
		},
	)
	return table, err
}

func (t *Table) read(look func() error) error {
	return t.results.owned.read(func(*C.ohmic_results) error { return look() })
}

// Unit is that of a signal, such as "V", or empty if it has none.
func (t *Table) Unit(signal string) (string, error) {
	return withText(signal, func(signal *C.char) (unit string, err error) {
		err = t.read(func() error {
			unit, err = askText(func() *C.char { return C.ohmic_table_unit(t.handle, signal) })
			return err
		})
		return unit, err
	})
}

// Scale is a copy of the time, the frequency or the swept value: always real numbers. Time steps are not even: they
// are short where voltages change fast.
func (t *Table) Scale() (values []float64, err error) {
	err = t.read(func() error {
		values, err = copyNumbers(func(first **C.double, rows *C.size_t) C.ohmic_status {
			return C.ohmic_table_scale(t.handle, first, rows)
		})
		return err
	})
	return values, err
}

// Real is a copy of a real signal, with a number for each row. Beside the names in Signals, "v(a,b)" is a
// difference. In a complex table "vdb(out)", "vm(out)", "vp(out)", "vr(out)" and "vi(out)" are decibels, magnitude,
// phase in radians, and the two parts. "@m1[gm]" is a value inside a device, after op, dc and tran, if all signals
// were kept.
func (t *Table) Real(signal string) ([]float64, error) {
	return withText(signal, func(signal *C.char) (values []float64, err error) {
		err = t.read(func() error {
			values, err = readReal(t.handle, signal)
			return err
		})
		return values, err
	})
}

// Complex is a copy of a complex signal.
func (t *Table) Complex(signal string) ([]complex128, error) {
	return withText(signal, func(signal *C.char) (values []complex128, err error) {
		err = t.read(func() error {
			values, err = readComplex(t.handle, signal)
			return err
		})
		return values, err
	})
}

// Value is the number of a signal that has only one, as after .op.
func (t *Table) Value(signal string) (float64, error) {
	values, err := t.Real(signal)
	return single(signal, values, err)
}

func readReal(table *C.ohmic_table, signal *C.char) ([]float64, error) {
	return copyNumbers(func(first **C.double, rows *C.size_t) C.ohmic_status {
		return C.ohmic_table_real(table, signal, first, rows)
	})
}

func readComplex(table *C.ohmic_table, signal *C.char) ([]complex128, error) {
	var first *C.double
	var rows C.size_t
	if err := call(func() C.ohmic_status { return C.ohmic_table_complex(table, signal, &first, &rows) }); err != nil {
		return nil, err
	}
	// The real and the imaginary part side by side, as Go has them.
	return slices.Clone(unsafe.Slice((*complex128)(unsafe.Pointer(first)), int(rows))), nil
}

func copyNumbers(get func(**C.double, *C.size_t) C.ohmic_status) ([]float64, error) {
	var first *C.double
	var rows C.size_t
	err := call(func() C.ohmic_status { return get(&first, &rows) })
	return goNumbers(first, rows), err
}

// goNumbers copies an array of C.
func goNumbers(first *C.double, count C.size_t) []float64 {
	return slices.Clone(unsafe.Slice((*float64)(unsafe.Pointer(first)), int(count)))
}

// goTexts copies an array of texts.
func goTexts(first **C.char, count C.size_t) []string {
	return goList(first, count, func(text *C.char) string { return C.GoString(text) })
}

// goList copies an array of C. It is nil without elements.
func goList[From, To any](first *From, count C.size_t, convert func(From) To) []To {
	if count == 0 {
		return nil
	}
	list := make([]To, count)
	for index, value := range unsafe.Slice(first, int(count)) {
		list[index] = convert(value)
	}
	return list
}
