package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"unsafe"
)

// Specification has limits for measurements, and the netlist and the conditions that they are for. Close it. What its
// methods find are ordinary values of Go, which need no Close.
type Specification struct {
	owned    *owned[*C.ohmic_specification]
	data     *SpecificationData
	warnings []Message
}

// SpecificationOptions say how a specification is read. The zero value and nil are good for most.
type SpecificationOptions struct {
	// Path is only for a text: its name in messages, in whose folder the netlist is looked for.
	Path string
	// Dialect is as in [LoadOptions]. It goes before the one in the specification.
	Dialect string
	// Parameters are values in place of those of .param statements that the specification does not change itself.
	Parameters map[string]float64
	// Seed is that of the random samples. Nil leaves it to the specification.
	Seed *uint64
}

// ParseSpecification reads a specification from a text, with its netlist. Options may be nil.
func ParseSpecification(ctx context.Context, text string, options *SpecificationOptions) (*Specification, error) {
	return loadSpecification(ctx, text, options, func(
		text *C.char, options *C.ohmic_specification_options,
		specification **C.ohmic_specification, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_specification_from_text(text, options, specification, messages)
	})
}

// OpenSpecification reads a file, with its netlist. Options may be nil.
func OpenSpecification(ctx context.Context, path string, options *SpecificationOptions) (*Specification, error) {
	return loadSpecification(ctx, path, options, func(
		path *C.char, options *C.ohmic_specification_options,
		specification **C.ohmic_specification, messages **C.ohmic_messages,
	) C.ohmic_status {
		return C.ohmic_specification_from_file(path, options, specification, messages)
	})
}

type loadSpecificationFunction func(
	*C.char, *C.ohmic_specification_options, **C.ohmic_specification, **C.ohmic_messages,
) C.ohmic_status

func loadSpecification(
	ctx context.Context, source string, options *SpecificationOptions, from loadSpecificationFunction,
) (*Specification, error) {
	if err := checkLibrary(); err != nil {
		return nil, err
	}
	if options == nil {
		options = &SpecificationOptions{}
	}
	w, err := newWatch(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	text := a.text(source)
	given := options.convert(&a, w)
	if a.err != nil {
		return nil, a.err
	}
	var handle *C.ohmic_specification
	var list *C.ohmic_messages
	var messages []Message
	var unread error
	err = w.run(
		func() C.ohmic_status { return from(text, given, &handle, &list) },
		func() { messages, unread = takeMessages(list) },
	)
	if err != nil {
		return nil, withMessages(err, messages)
	}
	specification := &Specification{
		owned:    own(handle, func(handle *C.ohmic_specification) { C.ohmic_specification_free(handle) }),
		warnings: messages,
	}
	data, unfound := ask(func() *C.ohmic_specification_data { return C.ohmic_specification_data_of(handle) })
	if unread != nil || unfound != nil {
		specification.Close()
		return nil, firstOf(unread, unfound)
	}
	specification.data = newSpecificationData(data)
	return specification, nil
}

func firstOf(errors ...error) error {
	for _, err := range errors {
		if err != nil {
			return err
		}
	}
	return nil
}

func (o *SpecificationOptions) convert(a *arena, w *watch) *C.ohmic_specification_options {
	given := one[C.ohmic_specification_options](a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.path = a.optional(o.Path)
	given.dialect = a.optional(o.Dialect)
	given.parameters, given.parameter_count = a.values(o.Parameters)
	if o.Seed != nil {
		given.seed, given.has_seed = C.uint64_t(*o.Seed), 1
	}
	given.stop = w.stop
	return given
}

// Close frees the specification. What it has found stays valid.
func (s *Specification) Close() error {
	if s != nil {
		s.owned.close()
	}
	return nil
}

// Data is what the specification asks for. Do not change it: all results share it.
func (s *Specification) Data() *SpecificationData { return s.data }

// Warnings are what there is to know about the specification and its netlist.
func (s *Specification) Warnings() []Message { return append([]Message(nil), s.warnings...) }

// CheckOptions are those that all methods of a [Specification] have.
type CheckOptions struct {
	// Jobs is how many threads are used. 0 means one for each core. Results do not depend on it.
	Jobs int
	// Progress is as in [RunOptions].
	Progress func(done float64)
}

// VerifyOptions say what to verify. The zero value and nil verify everything.
type VerifyOptions struct {
	CheckOptions
	// Condition and Sample run only the one with this number, from 1. 0 runs all.
	Condition int
	Sample    uint64
}

// OptimizeOptions say how to search. The zero value and nil are good for most.
type OptimizeOptions struct {
	CheckOptions
	// Simulations is the most of them. 0 means 200 sets of values, and 200 more for each variable.
	Simulations int
	// Seed chooses the places where the search looks. Nil is 1.
	Seed *uint64
}

// RankOptions say how to rank parts. The zero value and nil are good for most.
type RankOptions struct {
	CheckOptions
	// All ranks the parts for every .meas, and not only for those with a limit.
	All bool
}

// FaultsOptions say how to try faults. The zero value and nil are good for most.
type FaultsOptions struct {
	CheckOptions
}

// Verify simulates the circuit under all conditions and with all random samples, and compares it with the limits.
// Options may be nil.
//
// A limit that is missed is no error, and neither is a point that does not converge: look at Verdict. After the end
// of the context there are an error that wraps [ErrStopped] and what was finished, or nil if there is nothing. This
// is also true for the next three methods.
func (s *Specification) Verify(ctx context.Context, options *VerifyOptions) (*Verification, error) {
	if options == nil {
		options = &VerifyOptions{}
	}
	return check(ctx, s, options.CheckOptions, s.newVerification, func(
		a *arena, w *watch, handle *C.ohmic_specification, found **C.ohmic_verification,
	) func() C.ohmic_status {
		given := one[C.ohmic_verify_options](a)
		given.size = C.size_t(unsafe.Sizeof(*given))
		given.condition = a.count("the number of a condition", options.Condition)
		given.sample = C.uint64_t(options.Sample)
		given.jobs, given.progress, given.user, given.stop = options.convert(a, w)
		return func() C.ohmic_status { return C.ohmic_specification_verify(handle, given, found) }
	})
}

// Optimize looks for values of every .variable that keep the limits, and tells what the best ones give. Options may
// be nil.
func (s *Specification) Optimize(ctx context.Context, options *OptimizeOptions) (*Verification, error) {
	if options == nil {
		options = &OptimizeOptions{}
	}
	return check(ctx, s, options.CheckOptions, s.newVerification, func(
		a *arena, w *watch, handle *C.ohmic_specification, found **C.ohmic_verification,
	) func() C.ohmic_status {
		given := one[C.ohmic_optimize_options](a)
		given.size = C.size_t(unsafe.Sizeof(*given))
		given.simulations = a.count("the number of simulations", options.Simulations)
		if options.Seed != nil {
			given.seed, given.has_seed = C.uint64_t(*options.Seed), 1
		}
		given.jobs, given.progress, given.user, given.stop = options.convert(a, w)
		return func() C.ohmic_status { return C.ohmic_specification_optimize(handle, given, found) }
	})
}

// Rank moves each part to both ends of its tolerance, one at a time, and tells which one matters most. Options may be
// nil.
func (s *Specification) Rank(ctx context.Context, options *RankOptions) (*Ranking, error) {
	if options == nil {
		options = &RankOptions{}
	}
	return check(ctx, s, options.CheckOptions, s.newRanking, func(
		a *arena, w *watch, handle *C.ohmic_specification, found **C.ohmic_ranking,
	) func() C.ohmic_status {
		given := one[C.ohmic_rank_options](a)
		given.size = C.size_t(unsafe.Sizeof(*given))
		given.all = flag(options.All)
		given.jobs, given.progress, given.user, given.stop = options.convert(a, w)
		return func() C.ohmic_status { return C.ohmic_specification_rank(handle, given, found) }
	})
}

// Faults opens and shorts the pins of each part, one fault at a time, as .faults in the specification says. Options
// may be nil.
func (s *Specification) Faults(ctx context.Context, options *FaultsOptions) (*FaultReport, error) {
	if options == nil {
		options = &FaultsOptions{}
	}
	return check(ctx, s, options.CheckOptions, s.newFaultReport, func(
		a *arena, w *watch, handle *C.ohmic_specification, found **C.ohmic_fault_report,
	) func() C.ohmic_status {
		given := one[C.ohmic_faults_options](a)
		given.size = C.size_t(unsafe.Sizeof(*given))
		given.jobs, given.progress, given.user, given.stop = options.convert(a, w)
		return func() C.ohmic_status { return C.ohmic_specification_faults(handle, given, found) }
	})
}

// convert gives the last four members of the options of each function.
func (o *CheckOptions) convert(
	a *arena, w *watch,
) (C.size_t, C.ohmic_progress_fn, unsafe.Pointer, *C.ohmic_stop) {
	return a.count("the number of jobs", o.Jobs), w.progress(o.Progress != nil), w.user(a), w.stop
}

// check runs one of the four methods. prepare fills in the options and gives the call, and read copies what was found
// and frees it.
func check[H comparable, T any](
	ctx context.Context, s *Specification, options CheckOptions,
	read func(H) (*T, error),
	prepare func(*arena, *watch, *C.ohmic_specification, *H) func() C.ohmic_status,
) (*T, error) {
	w, err := newWatch(ctx, progressOnly(options.Progress))
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	var result *T
	err = s.owned.work(func(handle *C.ohmic_specification) error {
		// cgo lets the library write here, as there is nothing of Go in it.
		found := new(H)
		do := prepare(&a, w, handle, found)
		if a.err != nil {
			return a.err
		}
		var unread error
		err := w.run(do, func() {
			var none H
			if *found != none {
				result, unread = read(*found)
			}
		})
		return firstOf(err, unread)
	})
	return result, err
}
