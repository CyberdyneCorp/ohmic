package ohmic

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestCircuitSaysWhatItIs(t *testing.T) {
	circuit := closing[*Circuit](t)(Parse(context.Background(), filter+".op\n.tran 10u 5m\n", &LoadOptions{
		Dialect: "ngspice", Parameters: map[string]float64{"R": 2e3},
	}))
	if circuit.Title() != "A filter" || circuit.Dialect() != "ngspice" {
		t.Errorf("found %q in %q", circuit.Title(), circuit.Dialect())
	}
	if names := circuit.Analyses(); !reflect.DeepEqual(names, []string{"op", "tran"}) {
		t.Errorf("found the analyses %v", names)
	}
	values := must[map[string]float64](t)(circuit.Parameters())
	if !reflect.DeepEqual(values, map[string]float64{"r": 2000, "temper": 27}) {
		t.Errorf("found the parameters %v", values)
	}
}

func TestOpenReadsFilesAndSchematics(t *testing.T) {
	folder := t.TempDir()
	path := filepath.Join(folder, "main.cir")
	for name, text := range map[string]string{
		"main.cir": "Included\n.include load.inc\nV1 a 0 5\n.op\n", "load.inc": "R1 a 0 1k\n",
	} {
		if err := os.WriteFile(filepath.Join(folder, name), []byte(text), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	op := must[*Analysis](t)(run(t, closing[*Circuit](t)(Open(t.Context(), path, nil)), "").Analysis("op"))
	near(t, "the current", must[float64](t)(op.Value("i(v1)")), -5e-3, 1e-12)

	// A text finds the files beside its path.
	text := "Text\n.include load.inc\nV1 a 0 1\n.op\n"
	closing[*Circuit](t)(Parse(t.Context(), text, &LoadOptions{Path: filepath.Join(folder, "text.cir")}))

	schematic := closing[*Circuit](t)(
		Open(t.Context(), repository(t, "examples/schematics/kicad_channel.kicad_sch"), nil))
	if schematic.Title() == "" {
		t.Error("the schematic has no title")
	}

	_, err := Open(t.Context(), filepath.Join(folder, "nothing.cir"), nil)
	isKind(t, err, ErrFile)
}

func TestMistakesInNetlistsHavePlaces(t *testing.T) {
	_, err := Parse(t.Context(), "Mistake\nV1 in 0 5\nR1 in  out 1k5\nR2 out 0 1k\n", &LoadOptions{Path: "a.cir"})
	failure := isKind(t, err, ErrNetlist)
	if len(failure.Messages) != 1 {
		t.Fatalf("found %v", failure.Messages)
	}
	found := failure.Messages[0]
	found.Full, found.Text, found.Help = "", "", ""
	expected := Message{
		Severity: SeverityError, About: AboutNetlist, Code: "E0202", Path: "a.cir", Line: 3, Column: 12,
	}
	if found != expected {
		t.Errorf("found %+v", found)
	}
	if text := failure.Messages[0].String(); !strings.HasPrefix(text, "a.cir:3:12: error[E0202]: `1k5`") {
		t.Errorf("found %q", text)
	}
	if !strings.Contains(err.Error(), "1k5") || failure.Messages[0].Help == "" {
		t.Errorf("found %q", err)
	}

	circuit := parse(t, "Typing error\nV1 a 0 1\nR1 a 0 1k\n.op\n.print op v(b)\n")
	warnings := circuit.Warnings()
	if len(warnings) != 1 || warnings[0].Code != "W0704" || warnings[0].Severity != SeverityWarning {
		t.Errorf("found %v", warnings)
	}
}

func TestChangedCircuits(t *testing.T) {
	divider := parse(t, "A divider\n.param r=1k\nV1 in 0 12\nR1 in out {r}\nR2 out 0 {2*r}\n")
	for _, one := range []struct {
		values         map[string]float64
		level, current float64
	}{
		{nil, 8, -4e-3}, {map[string]float64{"r": 5e3}, 8, -0.8e-3}, {map[string]float64{"r2[r]": 1e3}, 6, -6e-3},
	} {
		changed := closing[*Circuit](t)(divider.WithValues(one.values))
		op := must[*Analysis](t)(run(t, changed, "op").Analysis("op"))
		near(t, "the level", must[float64](t)(op.Value("v(out)")), one.level, 1e-9)
		near(t, "the current", must[float64](t)(op.Value("i(v1)")), one.current, 1e-9)
	}
	changed := closing[*Circuit](t)(divider.WithAnalyses(".dc v1 0 1 0.5"))
	if names := changed.Analyses(); !reflect.DeepEqual(names, []string{"dc"}) {
		t.Errorf("found %v", names)
	}
	_, err := divider.WithValues(map[string]float64{"nothing": 1})
	isKind(t, err, ErrArgument)
	_, err = divider.WithAnalyses(".tran 1x5 1m")
	isKind(t, err, ErrNetlist)
}

func TestTextsWithAZeroByteAreRefused(t *testing.T) {
	_, err := Parse(t.Context(), "A\x00B\n", nil)
	isKind(t, err, ErrArgument)
	circuit := parse(t, filter)
	_, err = circuit.Run(t.Context(), "op\x00", nil)
	isKind(t, err, ErrArgument)
	_, err = circuit.WithValues(map[string]float64{"r\x00": 1})
	isKind(t, err, ErrArgument)
	_, err = must[*Analysis](t)(run(t, circuit, "op").Analysis("op")).Real("v(out)\x00")
	isKind(t, err, ErrArgument)
	_, err = ParseNumber("1\x00")
	isKind(t, err, ErrArgument)
}

func TestNumbersAndVersion(t *testing.T) {
	for text, expected := range map[string]float64{"4.7k": 4700, "2meg": 2e6, "1e-3": 1e-3} {
		if found := must[float64](t)(ParseNumber(text)); found != expected {
			t.Errorf("%s is %v", text, found)
		}
	}
	_, err := ParseNumber("many")
	isKind(t, err, ErrArgument)
	if !strings.Contains(Version(), ".") {
		t.Errorf("the version is %q", Version())
	}
}

func TestNothingWorksAfterClose(t *testing.T) {
	circuit := parse(t, filter)
	results := run(t, circuit, ".ac dec 5 1 1k\n.op")
	ac := must[*Analysis](t)(results.Analysis("ac"))
	table := must[*Table](t)(ac.Table("ac"))
	before := must[[]complex128](t)(table.Complex("v(out)"))
	first := before[0]
	point := must[*Point](t)(results.Point(0))
	live := closing[*Live](t)(circuit.Live(t.Context(), ".tran 1u 1"))

	for range 2 {
		for _, one := range []interface{ Close() error }{circuit, results, live} {
			if err := one.Close(); err != nil {
				t.Error(err)
			}
		}
	}
	if before[0] != first {
		t.Error("Close changed a slice")
	}
	last := func(_ any, err error) error { return err }
	for what, err := range map[string]error{
		"Circuit.Run":           last(circuit.Run(t.Context(), "op", nil)),
		"Circuit.Parameters":    last(circuit.Parameters()),
		"Circuit.WithValues":    last(circuit.WithValues(nil)),
		"Circuit.Live":          last(circuit.Live(t.Context(), "")),
		"Circuit.Rows":          last(circuit.Rows(t.Context(), "op", nil).Results()),
		"Results.Analysis":      last(results.Analysis("ac")),
		"Results.Point":         last(results.Point(0)),
		"Point.Analyses":        last(point.Analyses()),
		"Analysis.Tables":       last(ac.Tables()),
		"Analysis.Complex":      last(ac.Complex("v(out)")),
		"Analysis.Fourier":      last(ac.Fourier()),
		"Table.Scale":           last(table.Scale()),
		"Table.Unit":            last(table.Unit("v(out)")),
		"Live.Time":             last(live.Time()),
		"Live.GoOn":             live.GoOn(t.Context(), 1e-3),
		"Live.Drive":            live.Drive("v1"),
		"Live.GoOnWithRows":     last(live.GoOnWithRows(t.Context(), 1e-3)),
		"Live.SetResistance":    live.SetResistance("v1", 1),
		"Analysis.Measurement":  last(ac.Measurement("x")),
		"Analysis.Measurements": last(ac.Measurements()),
	} {
		if err != ErrClosed {
			t.Errorf("%s gives %v", what, err)
		}
	}
	var nothing *Results
	nothing.Close()
}

// ghostOf has the same handle, but does not keep it from being freed.
func ghostOf[H comparable](real *owned[H]) *owned[H] { return &owned[H]{handle: real.handle} }

func TestForgottenCloses(t *testing.T) {
	circuit := parse(t, filter)
	forget := func() *Results {
		results := must[*Results](t)(circuit.Run(t.Context(), "op", nil))
		return &Results{owned: ghostOf(results.owned), points: 1}
	}
	ghost := forget()
	if _, err := ghost.Analysis("op"); err != nil {
		t.Fatal(err)
	}
	for range 100 {
		runtime.GC()
		// The cleanups have a goroutine of their own.
		time.Sleep(10 * time.Millisecond)
		if _, err := ghost.Analysis("op"); errors.Is(err, ErrArgument) {
			return
		}
	}
	t.Error("the results were never freed")
}

func TestManyHandlesAndDeepStacks(t *testing.T) {
	// Handles are small numbers, which the runtime must not take for bad pointers when it moves a stack.
	circuit := parse(t, filter)
	var deep func(int) int
	deep = func(left int) int {
		var room [200]int
		if left == 0 {
			return room[0]
		}
		room[left%200] = deep(left - 1)
		return room[(left+1)%200]
	}
	var group sync.WaitGroup
	for range 50 {
		group.Add(1)
		go func() {
			defer group.Done()
			results, err := circuit.Run(context.Background(), "op", nil)
			if err != nil {
				t.Error(err)
				return
			}
			defer results.Close()
			deep(500)
			runtime.GC()
			if _, err := results.Analysis("op"); err != nil {
				t.Error(err)
			}
		}()
	}
	group.Wait()
}

func TestSeveralGoroutinesShareAndClose(t *testing.T) {
	circuit := must[*Circuit](t)(Parse(t.Context(), filter, nil))
	results := must[*Results](t)(circuit.Run(t.Context(), ".tran 1u 5m", nil))
	tran := must[*Analysis](t)(results.Analysis("tran"))
	expected := must[[]float64](t)(tran.Real("v(out,in)"))
	var group sync.WaitGroup
	start := make(chan struct{})
	for index := range 8 {
		group.Add(1)
		go func() {
			defer group.Done()
			<-start
			for range 50 {
				values, err := tran.Real("v(out,in)")
				if err == nil && !reflect.DeepEqual(values, expected) {
					t.Error("another goroutine gets other numbers")
				}
				if err != nil && err != ErrClosed {
					t.Error(err)
				}
				own, err := circuit.Run(t.Context(), "op", nil)
				own.Close()
				if err != nil && err != ErrClosed {
					t.Error(err)
				}
			}
			if index == 0 {
				results.Close()
				circuit.Close()
			}
		}()
	}
	close(start)
	group.Wait()
}
