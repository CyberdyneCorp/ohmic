package ohmic

import (
	"context"
	"errors"
	"math"
	"testing"
)

const pin = `A program charges a capacitor
Vpin pin 0   external rser=30
R1   pin out 10k
C1   out 0   1u
R2   out 0   100k
`

func TestLiveFollowsTheProgram(t *testing.T) {
	live := closing[*Live](t)(parse(t, pin).Live(t.Context(), ".tran 100u 50m"))
	if err := live.Drive("vpin", SourcePoint{0, 0}, SourcePoint{1e-6, 5}); err != nil {
		t.Fatal(err)
	}
	var times, values []float64
	for millisecond := 1; millisecond <= 20; millisecond++ {
		slice := must[*Results](t)(live.GoOnWithRows(t.Context(), float64(millisecond)*1e-3))
		tran := must[*Analysis](t)(slice.Analysis("tran"))
		times = append(times, must[[]float64](t)(tran.Scale())...)
		values = append(values, must[[]float64](t)(tran.Real("v(out)"))...)
		slice.Close()
	}
	level, tau := 5*100/110.03, 1e-6*100e3*10.03e3/110.03e3
	for row, time := range times {
		if time > 1e-5 {
			near(t, "the voltage", values[row], level*(1-math.Exp(-time/tau)), 2e-3)
		}
	}
	if now := must[float64](t)(live.Time()); now != 20e-3 || times[len(times)-1] != now {
		t.Errorf("the time is %v", now)
	}
	before := must[float64](t)(live.Value("v(out)"))
	if before != values[len(values)-1] {
		t.Errorf("the present value is %v", before)
	}
	if err := live.SetResistance("vpin", math.Inf(1)); err != nil {
		t.Fatal(err)
	}
	if err := live.GoOn(t.Context(), 30e-3); err != nil {
		t.Fatal(err)
	}
	near(t, "the voltage", must[float64](t)(live.Value("v(out)")), before*math.Exp(-0.1), 1e-3)
	if err := live.GoOn(t.Context(), 1); err != nil {
		t.Fatal(err)
	}
	if !must[bool](t)(live.HasEnded()) {
		t.Error("it goes on after its end")
	}
	isKind(t, live.GoOn(t.Context(), 2), ErrArgument)
	isKind(t, live.Drive("nothing", SourcePoint{2, 1}), ErrArgument)
	_, err := live.Value("v(nowhere)")
	isKind(t, err, ErrNotFound)
}

func TestContextsOfALiveAnalysis(t *testing.T) {
	live := closing[*Live](t)(parse(t, endless).Live(t.Context(), ""))
	ctx, cancel := context.WithCancel(t.Context())
	cancel()
	isKind(t, live.GoOn(ctx, 1e-6), ErrStopped)
	// Nothing has happened, so it can go on.
	if err := live.GoOn(t.Context(), 1e-6); err != nil {
		t.Fatal(err)
	}

	ctx, cancel = context.WithCancel(t.Context())
	stopped := make(chan error)
	go func() {
		for {
			// The loop below can be the first one, and then this one has to wait.
			if err := live.GoOn(ctx, 10); !errors.Is(err, ErrBusy) {
				stopped <- err
				return
			}
		}
	}()
	// Only one goroutine can use it.
	for {
		if _, err := live.Time(); err != nil {
			isKind(t, err, ErrBusy)
			break
		}
	}
	cancel()
	isKind(t, <-stopped, ErrStopped)
	if !must[bool](t)(live.HasEnded()) {
		t.Error("it goes on after a stop")
	}
}

func TestMistakesOfALiveAnalysis(t *testing.T) {
	circuit := parse(t, pin)
	_, err := circuit.Live(t.Context(), ".op")
	isKind(t, err, ErrArgument)
	_, err = circuit.Live(t.Context(), "")
	isKind(t, err, ErrArgument)
}
