// Package ohmic simulates circuits that are written as SPICE netlists.
//
// It calls the library ohmic-capi of the circuit simulator Ohmic through cgo. Build that library first: the
// guide at https://cyberdynecorp.github.io/ohmic/docs/library/go/ says how, and has complete programs.
//
//	circuit, err := ohmic.Parse(ctx, netlist, nil)
//	if err != nil {
//		return err
//	}
//	defer circuit.Close()
//	results, err := circuit.Run(ctx, ".tran 10u 5m", nil)
//	defer results.Close()
//	if err != nil {
//		return err
//	}
//	tran, err := results.Analysis("tran")
//	...
//	output, err := tran.Real("v(out)")
//
// # Memory
//
// A [Circuit], [Results], [Live] and a [Specification] hold memory outside of Go, which the garbage collector
// does not see. Close them. If one is forgotten, the runtime closes it some time after nobody can reach it any
// more. Closing twice, or closing nil, does nothing.
//
// Everything else is an ordinary value of Go. Slices of numbers are copies, which stay valid after Close and
// can be changed. A call after Close gives [ErrClosed].
//
// # Errors
//
// Every error of the simulator is an [*Error] and wraps one of [ErrNetlist], [ErrSimulation] and their
// neighbours. After [ErrSimulation], [ErrStopped] and [ErrFile] a run still gives results, with everything that
// was computed.
//
// # Contexts
//
// The end of a context stops a calculation soon. The error then wraps [ErrStopped] and the cause, such as
// [context.Canceled].
//
// # Goroutines
//
// Several goroutines can use the same [Circuit], [Results] and [Specification] at once, and close them while
// others use them. A [Live] has one user at a time: a second one gets [ErrBusy]. [Rows] belongs to one goroutine.
//
// # Names and files
//
// Names of signals, sources and parameters are written as in a netlist, where upper and lower case are the
// same. A netlist can read every file that the program may read, so do not load netlists of strangers.
package ohmic
