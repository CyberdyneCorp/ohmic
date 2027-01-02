package ohmic

import (
	"context"
	"errors"
	"math"
	"reflect"
	"strings"
	"testing"
	"time"
)

func TestTransientOfAFilter(t *testing.T) {
	results := run(t, parse(t, "A filter\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u ic=0\n"+
		".tran 10u 5m uic\n.meas tran half when v(out)=2.5\n.meas tran never when v(out)=9\n"), "")
	tran := must[*Analysis](t)(results.Analysis("TRAN"))
	table := must[*Table](t)(tran.Table("tran"))
	if !table.IsComplete || table.IsComplex || !table.HasScale || table.Name != "tran" || tran.Err != nil {
		t.Errorf("found %+v", table)
	}
	if len(table.Signals) < 3 || table.Signals[0] != "time" {
		t.Errorf("found the signals %v", table.Signals)
	}
	if unit := must[string](t)(table.Unit("V(OUT)")); unit != "V" {
		t.Errorf("found the unit %q", unit)
	}
	time, output := must[[]float64](t)(tran.Scale()), must[[]float64](t)(tran.Real("V(OUT)"))
	if len(time) != table.Rows || len(output) != table.Rows || table.Rows < 100 {
		t.Fatalf("there are %d rows, %d times and %d values", table.Rows, len(time), len(output))
	}
	for row := range time {
		near(t, "the voltage", output[row], 5*(1-math.Exp(-time[row]/1e-3)), 1e-3)
	}
	near(t, "the time", must[float64](t)(tran.Measurement("half")), 1e-3*math.Ln2, 1e-7)

	_, err := tran.Measurement("never")
	if failure := isKind(t, err, ErrNotFound); !strings.Contains(failure.Text, "has no value: ") {
		t.Errorf("found %v", failure)
	}
	measured := must[map[string]float64](t)(tran.Measurements())
	if len(measured) != 2 || !math.IsNaN(measured["never"]) || math.IsNaN(measured["half"]) {
		t.Errorf("found %v", measured)
	}
	if warnings := results.Warnings(); len(warnings) != 1 || !strings.Contains(warnings[0].Text, "never") {
		t.Errorf("found %v", warnings)
	}
	_, err = tran.Value("v(out)")
	isKind(t, err, ErrArgument)
	_, err = tran.Real("v(nowhere)")
	isKind(t, err, ErrNotFound)
	_, err = tran.Complex("v(out)")
	isKind(t, err, ErrArgument)
	_, err = results.Analysis("ac")
	isKind(t, err, ErrNotFound)
}

func TestSlicesAreCopies(t *testing.T) {
	tran := must[*Analysis](t)(run(t, parse(t, filter), ".tran 10u 1m").Analysis("tran"))
	first := must[[]float64](t)(tran.Real("v(out)"))
	expected := first[10]
	first[10] = 99
	if again := must[[]float64](t)(tran.Real("v(out)")); again[10] != expected {
		t.Error("a change of a slice changes the results")
	}
}

func TestComplexNumbersAndFourier(t *testing.T) {
	results := run(t, parse(t, "A filter\nV1 in 0 ac 1 sin(0 1 1k)\nR1 in out 1k\nC1 out 0 1u\n"+
		".ac dec 10 1 100k\n.tran 1u 10m 5m 1u\n.four 1k v(out)\n"), "")
	ac := must[*Analysis](t)(results.Analysis("ac"))
	output := must[[]complex128](t)(ac.Complex("v(out)"))
	decibels := must[[]float64](t)(ac.Real("vdb(out)"))
	for row, frequency := range must[[]float64](t)(ac.Scale()) {
		expected := 1 / complex(1, 2*math.Pi*frequency*1e-3)
		near(t, "the real part", real(output[row]), real(expected), 1e-9)
		near(t, "the imaginary part", imag(output[row]), imag(expected), 1e-9)
		near(t, "the level", decibels[row], 20*math.Log10(math.Hypot(real(expected), imag(expected))), 1e-6)
	}
	_, err := ac.Real("v(out)")
	isKind(t, err, ErrArgument)

	tran := must[*Analysis](t)(results.Analysis("tran"))
	all := must[[]Fourier](t)(tran.Fourier())
	if len(all) != 1 || all[0].Signal != "v(out)" || len(all[0].Magnitudes) != len(all[0].Frequencies) ||
		len(all[0].Phases) != len(all[0].Frequencies) {
		t.Fatalf("found %+v", all)
	}
	near(t, "the frequency", all[0].Frequencies[0], 1e3, 1e-9)
	near(t, "the fundamental", all[0].Magnitudes[0], 0.157, 1e-3)
	if all[0].Frequency != 1e3 || math.IsNaN(all[0].Distortion) || math.IsNaN(all[0].DC) {
		t.Errorf("found %+v", all[0])
	}
}

func TestSeveralTablesAndValuesInsideDevices(t *testing.T) {
	circuit := parse(t, `A transistor with a load
.model n nmos level=1 vto=0.7 kp=200u lambda=0.02
Vdd vdd 0   3
Vg  g   0   dc 1 ac 1
Rd  vdd d   10k
M1  d   g   0 0 n w=10u l=1u
`)
	results := run(t, circuit, ".op\n.noise v(d) vg dec 5 1 1k")
	op := must[*Analysis](t)(results.Analysis("op"))
	near(t, "gm", must[float64](t)(op.Value("@m1[gm]")), 6.25e-4, 1e-6)
	point := must[*Point](t)(results.Point(0))
	analyses := must[[]*Analysis](t)(point.Analyses())
	if len(analyses) != 2 || analyses[1].Name != "noise" {
		t.Fatalf("found %v", analyses)
	}
	tables := must[[]*Table](t)(analyses[1].Tables())
	if len(tables) != 2 || tables[1].Name != "integrated noise" {
		t.Fatalf("found %v", tables)
	}
	with := must[*Table](t)(analyses[1].TableWith("onoise_spectrum"))
	if with.Name != tables[0].Name {
		t.Errorf("the spectrum is in %q", with.Name)
	}
	if _, err := tables[1].Value("onoise_total"); err != nil {
		t.Error(err)
	}
	_, err := analyses[1].Scale()
	isKind(t, err, ErrArgument)
}

func TestVerilogAWritesText(t *testing.T) {
	folder := t.TempDir()
	write(t, folder, "load.va", "`include \"disciplines.vams\"\nmodule load(p, n);\ninout p, n; electrical p, n;\n"+
		"parameter real r = 1000;\nanalog begin\nI(p, n) <+ V(p, n) / r;\n"+
		"@(initial_step) $strobe(\"load of %g\", r);\nend\nendmodule\n")
	path := write(t, folder, "main.cir", "A model\n.hdl load.va\nV1 a 0 2\nN1 a 0 mine\n.model mine load r=500\n.op\n")
	op := must[*Analysis](t)(run(t, closing[*Circuit](t)(Open(t.Context(), path, nil)), "").Analysis("op"))
	near(t, "the current", must[float64](t)(op.Value("i(v1)")), -4e-3, 1e-9)
	if texts := must[[]string](t)(op.Output()); len(texts) != 1 || !strings.Contains(texts[0], "load of 500") {
		t.Errorf("found %q", texts)
	}
}

func TestSweeps(t *testing.T) {
	circuit := parse(t, `Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
`)
	results := closing[*Results](t)(circuit.Sweep(
		t.Context(), []Axis{{"load", []float64{25, 50}}, {"supply", []float64{5, 10}}}, "", &RunOptions{Jobs: 2}))
	if results.Len() != 4 {
		t.Fatalf("there are %d points", results.Len())
	}
	for index := range results.Len() {
		point := must[*Point](t)(results.Point(index))
		expected := map[string]float64{"load": []float64{25, 50}[index%2], "supply": []float64{5, 10}[index/2]}
		if !reflect.DeepEqual(point.Values, expected) || point.Err != nil || point.Name != "" {
			t.Errorf("point %d is %+v", index, point)
		}
		current := point.Values["supply"] / (50 + point.Values["load"])
		op := must[*Analysis](t)(point.Analysis("op"))
		near(t, "the power", must[float64](t)(op.Measurement("power")), current*current*point.Values["load"], 1e-9)
	}
	for _, index := range []int{-1, 4} {
		_, err := results.Point(index)
		isKind(t, err, ErrArgument)
	}

	listed := closing[*Results](t)(circuit.SweepPoints(
		t.Context(), []string{"r1[r]", "r2[r]"}, [][]float64{{1, 1}, {1, 3}, {2, 3}}, "op", nil))
	for index, expected := range []float64{5, 7.5, 6} {
		op := must[*Analysis](t)(must[*Point](t)(listed.Point(index)).Analysis("op"))
		near(t, "the level", must[float64](t)(op.Value("v(out)")), expected, 1e-6)
	}
	_, err := circuit.SweepPoints(t.Context(), []string{"load"}, [][]float64{{1}, {1, 2}}, "", nil)
	isKind(t, err, ErrArgument)
	_, err = circuit.Sweep(t.Context(), []Axis{{"nothing", []float64{1}}}, "", nil)
	isKind(t, err, ErrArgument)
	_, err = circuit.Run(t.Context(), "", &RunOptions{Jobs: -1})
	isKind(t, err, ErrArgument)
}

func TestSelectedSignals(t *testing.T) {
	circuit := parse(t, filter)
	results := closing[*Results](t)(circuit.Run(
		t.Context(), ".tran 10u 1m", &RunOptions{Signals: []string{"v(out)", "v(nowhere)"}}))
	table := must[*Table](t)(must[*Analysis](t)(results.Analysis("tran")).Table("tran"))
	if !reflect.DeepEqual(table.Signals, []string{"time", "v(out)"}) {
		t.Errorf("found %v", table.Signals)
	}
	if len(results.Warnings()) != 1 {
		t.Errorf("found %v", results.Warnings())
	}
}

func TestAFailureKeepsWhatWorked(t *testing.T) {
	circuit := parse(t, "Two sources\n.param second=1\nV1 a 0 1\nV2 a 0 {second}\nR1 a 0 1k\n.op\n")
	results, err := circuit.Run(t.Context(), "", nil)
	defer results.Close()
	isKind(t, err, ErrSimulation)
	op := must[*Analysis](t)(results.Analysis("op"))
	isKind(t, op.Err, ErrSimulation)
}

func TestAContextStopsARun(t *testing.T) {
	circuit := parse(t, endless)
	ctx, cancel := context.WithTimeout(t.Context(), 200*time.Millisecond)
	defer cancel()
	begin := time.Now()
	results, err := circuit.Run(ctx, "", nil)
	defer results.Close()
	isKind(t, err, ErrStopped)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Errorf("the error does not say why: %v", err)
	}
	if took := time.Since(begin); took > 20*time.Second {
		t.Errorf("the stop took %v", took)
	}
	tran := must[*Analysis](t)(results.Analysis("tran"))
	table := must[*Table](t)(tran.Table("tran"))
	if table.Rows == 0 || table.IsComplete {
		t.Errorf("found %+v", table)
	}
	isKind(t, tran.Err, ErrStopped)
	if errors.Is(tran.Err, ErrSimulation) {
		t.Errorf("a stop is no failure of the simulation: %v", tran.Err)
	}

	reason := errors.New("enough")
	ended, stop := context.WithCancelCause(t.Context())
	stop(reason)
	results, err = circuit.Run(ended, "", nil)
	if results != nil || !errors.Is(err, ErrStopped) || !errors.Is(err, reason) {
		t.Errorf("found %v and %v", results, err)
	}
	if _, err = Parse(ended, filter, nil); !errors.Is(err, reason) {
		t.Errorf("found %v", err)
	}
}

func TestAStoppedSweepSaysWhichPointsAreMissing(t *testing.T) {
	circuit := parse(t, "A load\n.param r=1\nV1 a 0 sin(0 1 1k)\nR1 a 0 {r}\n.tran 1u 20m\n")
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	values := make([]float64, 500)
	for index := range values {
		values[index] = float64(index + 1)
	}
	results, err := circuit.Sweep(ctx, []Axis{{Name: "r", Values: values}}, "", &RunOptions{
		Jobs: 1, Progress: func(float64) { cancel() },
	})
	defer results.Close()
	isKind(t, err, ErrStopped)
	last := must[*Point](t)(results.Point(results.Len() - 1))
	isKind(t, last.Err, ErrStopped)
}

func TestProgress(t *testing.T) {
	circuit := parse(t, endless)
	ctx, cancel := context.WithCancel(t.Context())
	calls := 0
	results, err := circuit.Run(ctx, "", &RunOptions{Progress: func(done float64) {
		calls++
		if done < 0 || done > 1 {
			t.Errorf("%v is done", done)
		}
		if calls == 3 {
			cancel()
		}
	}})
	defer results.Close()
	isKind(t, err, ErrStopped)
	if calls < 3 || !errors.Is(err, context.Canceled) {
		t.Errorf("%d calls, and the error %v", calls, err)
	}
	last := 0.0
	done := closing[*Results](t)(circuit.Run(t.Context(), ".tran 1n 100u", &RunOptions{
		Progress: func(done float64) { last = done },
	}))
	if last != 1 || done.Len() != 1 {
		t.Errorf("at the end %v is done", last)
	}
}

func TestAPanicInProgressComesOut(t *testing.T) {
	circuit := parse(t, endless)
	defer func() {
		if found := recover(); found != "enough" {
			t.Errorf("recovered %v", found)
		}
		// The library still works.
		run(t, circuit, "op")
	}()
	circuit.Run(t.Context(), "", &RunOptions{Progress: func(float64) { panic("enough") }})
	t.Error("the panic is lost")
}
