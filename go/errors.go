package ohmic

// #include "ohmic.h"
import "C"

import (
	"errors"
	"fmt"
	"runtime"
	"sync"
)

// Kinds of errors, for [errors.Is]. All but ErrClosed come wrapped in an [*Error].
var (
	// ErrArgument says that a call makes no sense, as with a parameter that does not exist.
	ErrArgument = errors.New("ohmic: argument")
	// ErrNetlist says that the text of a netlist, an analysis or a specification has errors, or a layout has.
	ErrNetlist = errors.New("ohmic: netlist")
	// ErrSimulation says that an analysis has no result, for example because it does not converge.
	ErrSimulation = errors.New("ohmic: simulation")
	// ErrNotFound says that there is no such signal, analysis, table or measurement, or that it has no value.
	ErrNotFound = errors.New("ohmic: not found")
	// ErrFile says that a file cannot be read or written.
	ErrFile = errors.New("ohmic: file")
	// ErrStopped says that a context ended the work.
	ErrStopped = errors.New("ohmic: stopped")
	// ErrBusy says that another goroutine is using the [Live].
	ErrBusy = errors.New("ohmic: busy")
	// ErrInternal says that Ohmic itself has a mistake. Please report it.
	ErrInternal = errors.New("ohmic: internal")
	// ErrClosed says that something was used after its Close.
	ErrClosed = errors.New("ohmic: used after Close")
)

var kinds = map[C.ohmic_status]error{
	C.OHMIC_ARGUMENT:   ErrArgument,
	C.OHMIC_NETLIST:    ErrNetlist,
	C.OHMIC_SIMULATION: ErrSimulation,
	C.OHMIC_NOT_FOUND:  ErrNotFound,
	C.OHMIC_FILE:       ErrFile,
	C.OHMIC_STOPPED:    ErrStopped,
	C.OHMIC_BUSY:       ErrBusy,
	C.OHMIC_INTERNAL:   ErrInternal,
}

// Error is an error of the simulator.
type Error struct {
	// Kind is one of the variables of this package, such as [ErrNetlist].
	Kind error
	// Text is a sentence. For mistakes in a netlist it has a line for each.
	Text string
	// Messages has the errors and warnings about a netlist, a specification or a layout that was not accepted.
	Messages []Message
	// Cause is why a context ended the work, and otherwise nil.
	Cause error
}

func (e *Error) Error() string {
	if e.Cause != nil {
		return fmt.Sprintf("ohmic: %s: %v", e.Text, e.Cause)
	}
	return "ohmic: " + e.Text
}

// Unwrap lets [errors.Is] find the kind and the cause.
func (e *Error) Unwrap() []error {
	if e.Cause != nil {
		return []error{e.Kind, e.Cause}
	}
	return []error{e.Kind}
}

func newError(status C.ohmic_status, text string) *Error {
	kind, isKnown := kinds[status]
	if !isKnown {
		kind = ErrInternal
	}
	return &Error{Kind: kind, Text: text}
}

func argumentError(format string, values ...any) *Error {
	return newError(C.OHMIC_ARGUMENT, fmt.Sprintf(format, values...))
}

// call makes an error of a status. The library keeps the text for each thread, so the goroutine stays on its
// thread until the text was read.
func call(do func() C.ohmic_status) error {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if status := do(); status != C.OHMIC_OK {
		return newError(status, C.GoString(C.ohmic_error_text()))
	}
	return nil
}

// ask is for functions of the library that answer 0 or null after an error.
func ask[T any](question func() T) (T, error) {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	C.ohmic_error_clear()
	answer := question()
	if status := C.ohmic_error_status(); status != C.OHMIC_OK {
		return answer, newError(status, C.GoString(C.ohmic_error_text()))
	}
	return answer, nil
}

// askText copies a text of the library.
func askText(question func() *C.char) (string, error) {
	text, err := ask(question)
	return C.GoString(text), err
}

// askAll collects count answers.
func askAll[T any](count func() C.size_t, get func(C.size_t) (T, error)) ([]T, error) {
	number, err := ask(count)
	if err != nil || number == 0 {
		return nil, err
	}
	all := make([]T, number)
	for index := range all {
		if all[index], err = get(C.size_t(index)); err != nil {
			return nil, err
		}
	}
	return all, nil
}

// checkLibrary fails if the program was compiled with the header of another library.
var checkLibrary = sync.OnceValue(func() error {
	if found := C.ohmic_abi_version(); found != C.OHMIC_ABI_VERSION {
		return argumentError("the library has the interface %d, but the program was compiled for %d",
			uint32(found), uint32(C.OHMIC_ABI_VERSION))
	}
	return nil
})

// Version is that of the library, such as "0.6.0".
func Version() string {
	return C.GoString(C.ohmic_version())
}

// ParseNumber reads a number with a SPICE suffix: "4.7k" is 4700, and "2meg" is two million.
func ParseNumber(text string) (float64, error) {
	var a arena
	defer a.free()
	given := a.text(text)
	if a.err != nil {
		return 0, a.err
	}
	var value C.double
	err := call(func() C.ohmic_status { return C.ohmic_parse_number(given, &value) })
	return float64(value), err
}
