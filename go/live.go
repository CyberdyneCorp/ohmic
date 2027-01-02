package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"sync"
)

// Live is a transient analysis that runs in slices beside your program. Close it.
//
// Two goroutines cannot use it at the same time: the second one gets [ErrBusy].
type Live struct {
	owned *owned[*C.ohmic_live]

	mutex    sync.Mutex
	warnings []Message
}

// SourcePoint says that a source has this value at this time.
type SourcePoint struct{ Time, Value float64 }

// Live begins a transient analysis. It computes the operating point and waits at time zero.
//
// tran is a statement such as ".tran 100u 3600", or empty for that of the netlist. If nobody knows the end, choose a
// stop time that surely suffices, such as an hour. The context is only for this call.
func (c *Circuit) Live(ctx context.Context, tran string) (*Live, error) {
	w, err := newWatch(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	given := a.optional(tran)
	if a.err != nil {
		return nil, a.err
	}
	live := &Live{}
	err = c.owned.work(func(handle *C.ohmic_circuit) error {
		var begun *C.ohmic_live
		var start *C.ohmic_results
		err := w.run(
			func() C.ohmic_status { return C.ohmic_circuit_live(handle, given, w.stop, &begun, &start) },
			func() {},
		)
		if err != nil {
			return err
		}
		live.owned = own(begun, func(handle *C.ohmic_live) { C.ohmic_live_free(handle) })
		return live.hear(newResults(start), true)
	})
	if err != nil {
		live.Close()
		return nil, err
	}
	return live, nil
}

// hear keeps the warnings of a slice, and closes it if nobody wants its rows.
func (l *Live) hear(slice *Results, isLast bool) error {
	err := slice.describe()
	l.mutex.Lock()
	l.warnings = append(l.warnings, slice.warnings...)
	l.mutex.Unlock()
	if isLast || err != nil {
		slice.Close()
	}
	return err
}

// Close frees the analysis.
func (l *Live) Close() error {
	if l != nil && l.owned != nil {
		l.owned.close()
	}
	return nil
}

// Warnings are all since the beginning.
func (l *Live) Warnings() []Message {
	l.mutex.Lock()
	defer l.mutex.Unlock()
	return append([]Message(nil), l.warnings...)
}

// Drive lets a source that is written with external, as in "Vpin a 0 external", follow these points, with straight
// lines between them. Two values at one time are a jump. They replace what the source was told for the time from the
// first of them on, and it keeps the last value. The times must not fall.
func (l *Live) Drive(source string, points ...SourcePoint) error {
	var a arena
	defer a.free()
	name := a.text(source)
	given, count := array(&a, points, func(point SourcePoint) C.ohmic_point {
		return C.ohmic_point{time: C.double(point.Time), value: C.double(point.Value)}
	})
	if a.err != nil {
		return a.err
	}
	return l.call(func(handle *C.ohmic_live) C.ohmic_status { return C.ohmic_live_drive(handle, name, given, count) })
}

// SetResistance changes the resistance in series with such a voltage source: 0 or more. Infinity disconnects it.
func (l *Live) SetResistance(source string, ohms float64) error {
	var a arena
	defer a.free()
	name := a.text(source)
	if a.err != nil {
		return a.err
	}
	return l.call(func(handle *C.ohmic_live) C.ohmic_status {
		return C.ohmic_live_set_resistance(handle, name, C.double(ohms))
	})
}

func (l *Live) call(do func(*C.ohmic_live) C.ohmic_status) error {
	return l.owned.work(func(handle *C.ohmic_live) error {
		return call(func() C.ohmic_status { return do(handle) })
	})
}

// GoOn goes on until exactly this time in seconds, or until the stop time if that comes first.
//
// After an error of the simulation or the end of the context the analysis has ended. If the context had ended before
// the call, nothing happens, and the analysis can go on.
func (l *Live) GoOn(ctx context.Context, until float64) error {
	slice, err := l.goOn(ctx, until)
	if err != nil {
		return err
	}
	return l.hear(slice, true)
}

// GoOnWithRows is GoOn, and gives results with one analysis and one table, which has the rows of this slice. Close
// them. One slice after the other gives the whole waveform. .meas, .four and values such as "@m1[gm]" are not computed
// for slices.
func (l *Live) GoOnWithRows(ctx context.Context, until float64) (*Results, error) {
	slice, err := l.goOn(ctx, until)
	if err != nil {
		return nil, err
	}
	if err := l.hear(slice, false); err != nil {
		return nil, err
	}
	return slice, nil
}

func (l *Live) goOn(ctx context.Context, until float64) (*Results, error) {
	w, err := newWatch(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer w.end()
	var slice *Results
	err = l.owned.work(func(handle *C.ohmic_live) error {
		var found *C.ohmic_results
		return w.run(
			func() C.ohmic_status { return C.ohmic_live_go_on(handle, C.double(until), w.stop, &found) },
			func() { slice = newResults(found) },
		)
	})
	return slice, err
}

// Time is the present time in seconds.
func (l *Live) Time() (float64, error) {
	var time C.double
	err := l.call(func(handle *C.ohmic_live) C.ohmic_status { return C.ohmic_live_time(handle, &time) })
	return float64(time), err
}

// HasEnded says whether the analysis is at its stop time, has failed or was stopped.
func (l *Live) HasEnded() (bool, error) {
	var ended C.int32_t
	err := l.call(func(handle *C.ohmic_live) C.ohmic_status { return C.ohmic_live_has_ended(handle, &ended) })
	return ended != 0, err
}

// Value is the present value of a signal, such as "v(out)", "v(a,b)" or "i(vpin)".
func (l *Live) Value(signal string) (float64, error) {
	return withText(signal, func(signal *C.char) (float64, error) {
		var value C.double
		err := l.call(func(handle *C.ohmic_live) C.ohmic_status { return C.ohmic_live_value(handle, signal, &value) })
		return float64(value), err
	})
}
