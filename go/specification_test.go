package ohmic

import (
	"context"
	"errors"
	"math"
	"path/filepath"
	"testing"
)

const divider = `Resistors of 1 %
.param supply=10
V1 in  0   {supply}
R1 in  out {agauss(1k, 10, 1)}
R2 out 0   {agauss(1k, 10, 1)}
.op
.meas op level find v(out)
`

const limits = `
.netlist divider.cir
.condition supply=9.9,10,10.1
.limit level target=5 tol=2% unit=V
.samples 2000 yield=90%
`

func dividerSpecification(t *testing.T, options SpecificationOptions) *Specification {
	t.Helper()
	folder := t.TempDir()
	write(t, folder, "divider.cir", divider)
	options.Path = filepath.Join(folder, "divider.spec")
	return closing[*Specification](t)(ParseSpecification(t.Context(), limits, &options))
}

func TestLimitsAndYield(t *testing.T) {
	specification := dividerSpecification(t, SpecificationOptions{})
	data := specification.Data()
	if data.Samples != 2000 || data.RequiredYield != 0.9 || len(data.Conditions) != 3 || len(data.Limits) != 1 {
		t.Errorf("found %+v", data)
	}
	found := must[*Verification](t)(specification.Verify(t.Context(), nil))
	sameDocument(t, found.JSON, verificationOf(found))
	// Both are in the guide about Python, which has the same specification.
	if found.Verdict != Missed || math.Abs(found.Yield.Share-0.8245) > 1e-9 {
		t.Errorf("found %v with %+v", found.Verdict, found.Yield)
	}
	worst := found.Limits[0].Worst
	near(t, "the worst level", worst.Value, 5.181, 1e-3)
	one := must[*Verification](t)(specification.Verify(t.Context(), &VerifyOptions{
		Condition: worst.Condition, Sample: worst.Sample, CheckOptions: CheckOptions{Jobs: 1},
	}))
	if one.Points != 1 || one.Limits[0].Worst.Value != worst.Value {
		t.Errorf("found %+v", one.Limits[0].Worst)
	}

	seed := uint64(7)
	other := dividerSpecification(t, SpecificationOptions{Seed: &seed, Parameters: map[string]float64{"temper": 50}})
	if again := must[*Verification](t)(other.Verify(t.Context(), nil)); again.Limits[0].Worst.Value == worst.Value {
		t.Error("another seed gives the same samples")
	}
}

func TestAStoppedCheckKeepsWhatIsFinished(t *testing.T) {
	specification := dividerSpecification(t, SpecificationOptions{})
	ctx, cancel := context.WithCancel(t.Context())
	cancel()
	found, err := specification.Verify(ctx, nil)
	isKind(t, err, ErrStopped)
	if found != nil && !found.Interrupted {
		t.Errorf("found %+v", found)
	}

	folder := t.TempDir()
	write(t, folder, "long.cir", divider+".tran 1u 10m\n.meas tran late find v(out) at=9m\n")
	path := write(t, folder, "long.spec", ".netlist long.cir\n.limit late min=0\n.samples 1000000 yield=99%\n")
	long := closing[*Specification](t)(OpenSpecification(t.Context(), path, nil))
	ctx, cancel = context.WithCancel(t.Context())
	defer cancel()
	// Points are kept in groups, which grow with the threads. A stop in the first one leaves nothing.
	part, err := long.Verify(ctx, &VerifyOptions{CheckOptions: CheckOptions{Jobs: 1, Progress: func(done float64) {
		if done > 1e-4 {
			cancel()
		}
	}}})
	isKind(t, err, ErrStopped)
	if !errors.Is(err, context.Canceled) || part == nil || !part.Interrupted || part.Points == 0 {
		t.Errorf("found %+v and %v", part, err)
	}
}

func TestMistakesInSpecifications(t *testing.T) {
	_, err := ParseSpecification(t.Context(), ".netlist nothing.cir\n.limit a min=1\n", nil)
	if failure := isKind(t, err, ErrNetlist); len(failure.Messages) == 0 {
		t.Errorf("found %v", failure)
	}
	_, err = OpenSpecification(t.Context(), filepath.Join(t.TempDir(), "nothing.spec"), nil)
	isKind(t, err, ErrFile)
	specification := dividerSpecification(t, SpecificationOptions{})
	_, err = specification.Verify(t.Context(), &VerifyOptions{Condition: 9})
	isKind(t, err, ErrArgument)
	_, err = specification.Verify(t.Context(), &VerifyOptions{Condition: -1})
	isKind(t, err, ErrArgument)
	specification.Close()
	_, err = specification.Rank(t.Context(), nil)
	if !errors.Is(err, ErrClosed) {
		t.Errorf("found %v", err)
	}
}
