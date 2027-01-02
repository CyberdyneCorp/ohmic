package ohmic

// #include "ohmic.h"
import "C"

import (
	"context"
	"errors"
	"iter"
	"slices"
	"strings"
	"unsafe"
)

// RowsOptions say what to do with rows while they are computed. The zero value and nil are good for most.
type RowsOptions struct {
	// RunOptions choose the signals for the blocks, the file and the results. Jobs has no effect, as there is only
	// one point.
	RunOptions
	// BlockRows is the most rows of a block. 0 leaves it to Ohmic, which takes up to half a megabyte.
	BlockRows int
	// RawPath is a raw file that gets the rows, as with "ohmic run -o". A file that exists is replaced, but not one
	// that the circuit was read from.
	RawPath string
	// RawASCII writes the numbers of this file as text.
	RawASCII bool
	// Discard leaves the rows out of the results, which then need no more memory for a longer run. The values of
	// .meas and .four are still there, but not after a break, as they need the whole analysis.
	Discard bool
}

// Event is what a [Block] is about.
type Event int

const (
	// TableBegins comes with a new table, before its first row.
	TableBegins Event = C.OHMIC_ROWS_BEGIN
	// RowsCome is for more rows of the table.
	RowsCome Event = C.OHMIC_ROWS_MORE
	// TableEnds says that the table is complete. It does not come if the analysis fails or is stopped.
	TableEnds Event = C.OHMIC_ROWS_END
)

func (e Event) String() string {
	return name(map[Event]string{TableBegins: "begins", RowsCome: "rows", TableEnds: "ends"}, e)
}

// Block is news of a run. It is a copy, and stays valid.
type Block struct {
	Event Event
	// Table is the number of the table in this run, from 0. Most analyses have one table, and .noise has two.
	Table int
	// Name is what the table holds, such as "tran".
	Name string
	// Signals are the names of the signals, the scale first. All blocks of a table share them.
	Signals []string
	// Units are those of the signals, such as "V", and may be empty texts.
	Units []string
	// IsComplex says that each signal has two numbers, its real and its imaginary part, as after .ac.
	IsComplex bool
	// First is the number of the first row. At the end of a table it is the number of all rows.
	First int
	// Count is how many rows there are in Values.
	Count int
	// Values has the first row, then the second, and so on.
	Values []float64
}

// Index is the place of a signal in Signals, or -1. Upper and lower case are the same.
func (b *Block) Index(signal string) int {
	return slices.IndexFunc(b.Signals, func(name string) bool { return strings.EqualFold(name, signal) })
}

// Row has the numbers of one row, from 0 to Count-1. It is a part of Values.
func (b *Block) Row(row int) []float64 {
	width := b.width()
	return b.Values[row*width : (row+1)*width : (row+1)*width]
}

func (b *Block) width() int {
	if b.IsComplex {
		return 2 * len(b.Signals)
	}
	return len(b.Signals)
}

// At is the number of a signal, by its place in Signals, in one row. It is the real part if the table is complex.
func (b *Block) At(row, signal int) float64 {
	if b.IsComplex {
		return b.Row(row)[2*signal]
	}
	return b.Row(row)[signal]
}

// ComplexAt is the complex number of a signal in one row.
func (b *Block) ComplexAt(row, signal int) complex128 {
	if b.IsComplex {
		numbers := b.Row(row)[2*signal:]
		return complex(numbers[0], numbers[1])
	}
	return complex(b.At(row, signal), 0)
}

func newBlock(rows *C.ohmic_rows) *Block {
	block := &Block{
		Event:     Event(rows.event),
		Table:     int(rows.table),
		Name:      C.GoString(rows.name),
		IsComplex: rows.is_complex != 0,
		First:     int(rows.first),
		Count:     int(rows.count),
	}
	signals := int(rows.signal_count)
	if block.Event == TableBegins {
		block.Signals = goTexts(rows.signals, rows.signal_count)
		block.Units = goTexts(rows.units, rows.signal_count)
	}
	numbers := block.Count * signals
	if block.IsComplex {
		numbers *= 2
	}
	block.Values = goNumbers(rows.values, C.size_t(numbers))
	return block
}

// Rows are analyses whose rows come while they are computed. It is used once, by one goroutine: go through Blocks,
// and then ask for the Results.
type Rows struct {
	ctx      context.Context
	circuit  *Circuit
	analyses string
	options  RowsOptions
	hasBegun bool
	results  *Results
	err      error
}

// Rows prepares analyses, as for [Circuit.Run], and nothing runs yet. Options may be nil.
//
//	rows := circuit.Rows(ctx, ".tran 1u 1", nil)
//	for block := range rows.Blocks() {
//		...
//	}
//	results, err := rows.Results()
func (c *Circuit) Rows(ctx context.Context, analyses string, options *RowsOptions) *Rows {
	if options == nil {
		options = &RowsOptions{}
	}
	return &Rows{ctx: ctx, circuit: c, analyses: analyses, options: *options}
}

// Blocks runs the analyses, and gives their rows in blocks meanwhile. They come about 20 times each second, or as
// soon as a block is full. The simulation goes on while the loop works, but waits if several blocks are not taken yet.
//
// A break ends the run, and so does the end of the context. The loop may use everything of this package, also to run
// other analyses. Look at the error of [Rows.Results] after it.
func (r *Rows) Blocks() iter.Seq[*Block] {
	return func(yield func(*Block) bool) {
		if r.hasBegun {
			return
		}
		r.hasBegun = true
		// It stays if the loop panics.
		r.err = newError(C.OHMIC_STOPPED, "the loop over the blocks did not end")
		isLeft := false
		var heading *Block
		r.results, r.err = r.run(func(one news) bool {
			if one.block == nil {
				r.options.Progress(one.done)
				return true
			}
			if one.block.Event == TableBegins {
				heading = one.block
			}
			one.block.Signals, one.block.Units = heading.Signals, heading.Units
			isLeft = !yield(one.block)
			return !isLeft
		}, true)
		if isLeft && r.ctx.Err() == nil && errors.Is(r.err, ErrStopped) {
			// Nobody but the loop has stopped it.
			r.err = nil
		}
	}
}

// Results are those of the run, for you to close. Without a loop over Blocks before, this runs the analyses.
//
// They have all rows that were computed, which can be some more than the loop got, or no tables with Discard. After a
// break there is no error, and [Table.IsComplete] is false. Other errors are as for [Circuit.Run]. If the raw file
// cannot be written, the error wraps [ErrFile].
func (r *Rows) Results() (*Results, error) {
	if !r.hasBegun {
		r.hasBegun = true
		r.results, r.err = r.run(progressOnly(r.options.Progress), false)
	}
	return r.results, r.err
}

func (r *Rows) run(deliver func(news) bool, wantsRows bool) (*Results, error) {
	w, err := newWatch(r.ctx, deliver)
	if err != nil {
		return nil, err
	}
	defer w.end()
	var a arena
	defer a.free()
	given := one[C.ohmic_rows_options](&a)
	given.size = C.size_t(unsafe.Sizeof(*given))
	given.block_rows = a.count("the number of rows in a block", r.options.BlockRows)
	given.raw_path = a.optional(r.options.RawPath)
	given.raw_ascii = flag(r.options.RawASCII)
	given.discard = flag(r.options.Discard)
	given.function = w.rows(wantsRows)
	given.user = w.user(&a)
	if a.err != nil {
		return nil, a.err
	}
	return r.circuit.runWatched(w, r.analyses, &r.options.RunOptions, func(
		handle *C.ohmic_circuit, analyses *C.char, options *C.ohmic_run_options, results **C.ohmic_results,
	) C.ohmic_status {
		return C.ohmic_circuit_run_rows(handle, analyses, options, given, results)
	})
}

func flag(value bool) C.int32_t {
	if value {
		return 1
	}
	return 0
}
