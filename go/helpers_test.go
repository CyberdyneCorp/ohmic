package ohmic

import (
	"context"
	"errors"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

const filter = `A filter
.param r=1k
V1 in  0   dc 1 ac 1 pulse(0 1 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
`

// endless would need hours.
const endless = `Ten seconds in steps of a nanosecond
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
`

// must ends the test after an error.
func must[T any](t testing.TB) func(T, error) T {
	t.Helper()
	return func(value T, err error) T {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
}

// closing closes something at the end of a test.
func closing[T interface{ Close() error }](t testing.TB) func(T, error) T {
	t.Helper()
	return func(value T, err error) T {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { value.Close() })
		return value
	}
}

func parse(t testing.TB, netlist string) *Circuit {
	t.Helper()
	return closing[*Circuit](t)(Parse(context.Background(), netlist, nil))
}

func run(t testing.TB, circuit *Circuit, analyses string) *Results {
	t.Helper()
	return closing[*Results](t)(circuit.Run(context.Background(), analyses, nil))
}

func near(t testing.TB, what string, found, expected, tolerance float64) {
	t.Helper()
	if !(math.Abs(found-expected) <= tolerance) {
		t.Errorf("%s is %v, and not %v", what, found, expected)
	}
}

func isKind(t testing.TB, err, kind error) *Error {
	t.Helper()
	var failure *Error
	if !errors.Is(err, kind) || !errors.As(err, &failure) {
		t.Fatalf("expected the error %q, but this is %v", kind, err)
	}
	return failure
}

// repository is a file of the repository. Tests that need one are skipped in a copy of the module alone.
func repository(t testing.TB, name string) string {
	t.Helper()
	path := filepath.Join("..", filepath.FromSlash(name))
	if _, err := os.Stat(path); err != nil {
		t.Skipf("there is no %s", path)
	}
	return path
}

// program is the command line program, which the variable OHMIC names. With OHMIC_REQUIRE_PROGRAM its absence is a
// failure.
func program(t testing.TB) string {
	t.Helper()
	path := os.Getenv("OHMIC")
	if path == "" {
		if os.Getenv("OHMIC_REQUIRE_PROGRAM") != "" {
			t.Fatal("OHMIC does not name the program")
		}
		t.Skip("OHMIC does not name the program")
	}
	return must[string](t)(filepath.Abs(path))
}

// printed is what the program writes on its standard output. An exit code that is not 0 can also be an answer.
func printed(t testing.TB, arguments ...string) string {
	t.Helper()
	command := exec.Command(program(t), arguments...)
	output, err := command.Output()
	if len(output) == 0 {
		t.Fatalf("%v: %v", arguments, err)
	}
	return string(output)
}

func write(t testing.TB, folder, name, text string) string {
	t.Helper()
	path := filepath.Join(folder, name)
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}
