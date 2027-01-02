package ohmic

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"strings"
	"testing"
)

func TestBlocksHaveAllRows(t *testing.T) {
	circuit := parse(t, filter)
	analyses := ".tran 1u 5m\n.ac dec 20 1 1meg"
	rows := circuit.Rows(t.Context(), analyses, &RowsOptions{BlockRows: 7})
	events := map[Event]int{}
	values := [][]float64{nil, nil}
	for block := range rows.Blocks() {
		events[block.Event]++
		if block.Count > 7 || block.Index("V(OUT)") < 1 || block.Units[block.Index("v(out)")] != "V" {
			t.Fatalf("found %+v", block)
		}
		width := len(block.Signals)
		if block.IsComplex {
			width *= 2
		}
		if block.First*width != len(values[block.Table]) {
			t.Fatalf("a block begins at row %d after %d numbers", block.First, len(values[block.Table]))
		}
		for row := range block.Count {
			values[block.Table] = append(values[block.Table], block.Row(row)...)
			if block.ComplexAt(row, 1) != complex(block.At(row, 1), imaginary(block, row)) {
				t.Fatal("the parts of a number differ")
			}
		}
	}
	if events[TableBegins] != 2 || events[TableEnds] != 2 || events[RowsCome] < 10 {
		t.Errorf("found %v", events)
	}
	results := closing[*Results](t)(rows.Results())
	expected := run(t, circuit, analyses)
	for index, name := range []string{"tran", "ac"} {
		for _, one := range []*Results{results, expected} {
			table := must[*Table](t)(must[*Analysis](t)(one.Analysis(name)).Table(name))
			if !reflect.DeepEqual(values[index], flat(t, table)) {
				t.Errorf("the blocks of %s have other numbers", name)
			}
		}
	}
	for range rows.Blocks() {
		t.Error("a second loop gets rows")
	}
}

func imaginary(block *Block, row int) float64 {
	if block.IsComplex {
		return block.Row(row)[3]
	}
	return 0
}

// flat has the first row of a table, then the second, and so on.
func flat(t testing.TB, table *Table) []float64 {
	t.Helper()
	width := len(table.Signals)
	if table.IsComplex {
		width *= 2
	}
	numbers := make([]float64, width*table.Rows)
	for column, signal := range table.Signals {
		if table.IsComplex {
			for row, value := range must[[]complex128](t)(table.Complex(signal)) {
				numbers[row*width+2*column], numbers[row*width+2*column+1] = real(value), imag(value)
			}
			continue
		}
		for row, value := range must[[]float64](t)(table.Real(signal)) {
			numbers[row*width+column] = value
		}
	}
	return numbers
}

func TestABreakKeepsTheRows(t *testing.T) {
	circuit := parse(t, endless)
	rows := circuit.Rows(t.Context(), "", nil)
	seen := 0
	for block := range rows.Blocks() {
		seen += block.Count
		if seen > 100 {
			break
		}
	}
	results := closing[*Results](t)(rows.Results())
	table := must[*Table](t)(must[*Analysis](t)(results.Analysis("tran")).Table("tran"))
	if table.Rows < seen || table.IsComplete {
		t.Errorf("after %d rows there are %+v", seen, table)
	}
}

func TestAContextEndsTheLoop(t *testing.T) {
	circuit := parse(t, endless)
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	rows := circuit.Rows(ctx, "", nil)
	seen := 0
	for block := range rows.Blocks() {
		seen += block.Count
		if seen > 100 {
			cancel()
		}
	}
	results, err := rows.Results()
	defer results.Close()
	isKind(t, err, ErrStopped)
	if !errors.Is(err, context.Canceled) || results == nil {
		t.Errorf("found %v and %v", results, err)
	}
}

func TestTheLoopMayUseThePackage(t *testing.T) {
	circuit := must[*Circuit](t)(Parse(t.Context(), filter, nil))
	rows := circuit.Rows(t.Context(), ".tran 1u 5m", nil)
	count := 0
	for range rows.Blocks() {
		if count == 0 {
			run(t, circuit, "op")
			circuit.Close()
		}
		count++
	}
	closing[*Results](t)(rows.Results())
	if count < 3 {
		t.Errorf("there were %d blocks", count)
	}
}

func TestAPanicAndAnEndInTheLoop(t *testing.T) {
	circuit := parse(t, endless)
	rows := circuit.Rows(t.Context(), "", nil)
	func() {
		defer func() {
			if found := recover(); found != "enough" {
				t.Errorf("recovered %v", found)
			}
		}()
		for range rows.Blocks() {
			panic("enough")
		}
	}()
	_, err := rows.Results()
	isKind(t, err, ErrStopped)

	ended := make(chan struct{})
	go func() {
		defer close(ended)
		for range circuit.Rows(t.Context(), "", nil).Blocks() {
			// As t.FailNow does.
			runtime.Goexit()
		}
	}()
	<-ended
	run(t, circuit, "op")
}

func TestRawFilesAndDiscardedRows(t *testing.T) {
	circuit := parse(t, filter+".tran 1u 1m\n.meas tran last find v(out) at=1m\n")
	path := filepath.Join(t.TempDir(), "rows.raw")
	calls := 0
	results := closing[*Results](t)(circuit.Rows(t.Context(), "", &RowsOptions{
		RunOptions: RunOptions{Signals: []string{"v(out)"}, Progress: func(float64) { calls++ }},
		RawPath:    path, RawASCII: true, Discard: true,
	}).Results())
	tran := must[*Analysis](t)(results.Analysis("tran"))
	near(t, "the voltage", must[float64](t)(tran.Measurement("last")), 0.632, 1e-3)
	if tables := must[[]*Table](t)(tran.Tables()); len(tables) != 0 {
		t.Errorf("found %v", tables)
	}
	text := string(must[[]byte](t)(os.ReadFile(path)))
	if !strings.Contains(text, "v(out)") || strings.Contains(text, "v(in)") || !strings.Contains(text, "Values:") {
		t.Errorf("the file has %.300s", text)
	}
	if calls == 0 {
		t.Error("there was no progress")
	}
	_, err := circuit.Rows(t.Context(), "", &RowsOptions{RawPath: filepath.Join(path, "no")}).Results()
	isKind(t, err, ErrFile)
	_, err = circuit.Rows(t.Context(), "", &RowsOptions{BlockRows: -1}).Results()
	isKind(t, err, ErrArgument)
}
