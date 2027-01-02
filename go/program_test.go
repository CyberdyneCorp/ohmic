package ohmic

import (
	"encoding/csv"
	"encoding/json"
	"io/fs"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"testing"
)

// The example netlists give the numbers of the command line program, bit for bit.
func TestExamplesLikeTheProgram(t *testing.T) {
	if testing.Short() {
		t.Skip("takes minutes")
	}
	folder := repository(t, "examples")
	program(t)
	count := 0
	err := filepath.WalkDir(folder, func(path string, _ fs.DirEntry, err error) error {
		if err == nil && filepath.Ext(path) == ".cir" {
			count++
			t.Run(filepath.Base(path), func(t *testing.T) { compareExample(t, path) })
		}
		return err
	})
	if err != nil || count < 10 {
		t.Errorf("%d examples, and the error %v", count, err)
	}
}

type documentedPoint struct {
	Parameters map[string]any
	Analyses   []struct {
		Name         string
		Measurements []struct {
			Name  string
			Value *float64
		}
	}
}

func compareExample(t *testing.T, path string) {
	data := filepath.Join(t.TempDir(), "data.csv")
	command := exec.Command(program(t), "run", path, "--no-script", "--json", "--quiet", "-o", data)
	var said strings.Builder
	command.Stderr = &said
	output, err := command.Output()
	circuit := closing[*Circuit](t)(Open(t.Context(), path, nil))
	results, failure := circuit.Sweep(t.Context(), nil, "", nil)
	defer results.Close()
	if strings.Contains(said.String(), "asks for no analysis") {
		isKind(t, failure, ErrArgument)
		return
	}
	if err != nil || failure != nil {
		t.Fatalf("the program says %v %s, and the package %v", err, said.String(), failure)
	}
	var document struct{ Points []documentedPoint }
	if err := json.Unmarshal(output, &document); err != nil {
		t.Fatal(err)
	}
	if len(document.Points) != results.Len() {
		t.Fatalf("%d points, and not %d", results.Len(), len(document.Points))
	}
	written := readBlocks(t, data, len(document.Points))
	for index, expected := range document.Points {
		point := must[*Point](t)(results.Point(index))
		lead := 0
		if len(document.Points) > 1 {
			// The number of the point and its values come first.
			lead = 1 + len(expected.Parameters)
		}
		comparePoint(t, point, expected, written[index], lead)
	}
}

func comparePoint(t *testing.T, point *Point, expected documentedPoint, blocks []csvBlock, lead int) {
	t.Helper()
	analyses := must[[]*Analysis](t)(point.Analyses())
	if len(analyses) != len(expected.Analyses) {
		t.Fatalf("%d analyses, and not %d", len(analyses), len(expected.Analyses))
	}
	var tables []*Table
	for index, analysis := range analyses {
		tables = append(tables, must[[]*Table](t)(analysis.Tables())...)
		measured := must[map[string]float64](t)(analysis.Measurements())
		for _, one := range expected.Analyses[index].Measurements {
			value, isThere := measured[one.Name]
			if !isThere || (one.Value == nil) != math.IsNaN(value) || one.Value != nil && *one.Value != value {
				t.Errorf("%s is %v", one.Name, value)
			}
		}
	}
	if len(tables) != len(blocks) {
		t.Fatalf("%d tables, and not %d", len(tables), len(blocks))
	}
	for _, block := range blocks {
		if !slices.ContainsFunc(tables, func(table *Table) bool { return block.isSame(t, table, lead) }) {
			t.Errorf("no table has the numbers of %v", block.header)
		}
	}
}

// csvBlock is a table that the program wrote, by columns.
type csvBlock struct {
	header  []string
	columns [][]float64
}

func (b csvBlock) isSame(t *testing.T, table *Table, lead int) bool {
	t.Helper()
	for index, name := range b.header[lead:] {
		if !slices.EqualFunc(column(t, table, name), b.columns[lead+index], isSameNumber) {
			return false
		}
	}
	return true
}

// column is a signal, or the part of it that a name such as "re(v(out))" says. It is nil if the table has no such
// signal.
func column(t *testing.T, table *Table, name string) []float64 {
	t.Helper()
	isReal := strings.HasPrefix(name, "re(")
	if !table.IsComplex || !isReal && !strings.HasPrefix(name, "im(") {
		values, err := table.Real(name)
		if err != nil {
			isKind(t, err, ErrNotFound)
		}
		return values
	}
	signal := name[len("re(") : len(name)-1]
	// Decibels and other real numbers of a complex signal have no imaginary part.
	values, err := table.Real(signal)
	if err == nil && !isReal {
		clear(values)
	}
	if err == nil {
		return values
	}
	numbers, err := table.Complex(signal)
	if err != nil {
		isKind(t, err, ErrNotFound)
	}
	for _, value := range numbers {
		if isReal {
			values = append(values, real(value))
		} else {
			values = append(values, imag(value))
		}
	}
	return values
}

func isSameNumber(one, other float64) bool {
	return one == other || math.IsNaN(one) && math.IsNaN(other)
}

// readBlocks reads tables, by the number of their point from zero.
func readBlocks(t *testing.T, path string, points int) map[int][]csvBlock {
	t.Helper()
	found := map[int][]csvBlock{}
	for _, text := range strings.Split(string(must[[]byte](t)(os.ReadFile(path))), "\n\n") {
		records := must[[][]string](t)(csv.NewReader(strings.NewReader(text)).ReadAll())
		parts := map[int]csvBlock{}
		for _, record := range records[1:] {
			point := 0
			if points > 1 {
				point = int(must[float64](t)(strconv.ParseFloat(record[0], 64))) - 1
			}
			part, isThere := parts[point]
			if !isThere {
				part = csvBlock{records[0], make([][]float64, len(record))}
				parts[point] = part
			}
			for index, cell := range record {
				value, err := strconv.ParseFloat(cell, 64)
				if err != nil && index >= 1 {
					value = math.NaN()
				}
				part.columns[index] = append(part.columns[index], value)
			}
		}
		for point, part := range parts {
			found[point] = append(found[point], part)
		}
	}
	return found
}
