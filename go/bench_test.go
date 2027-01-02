package ohmic

import (
	"context"
	"runtime"
	"testing"
)

// rectifier has a row at least every microsecond, so 500,000 and a few with the next line.
const rectifier = `A rectifier
V1 in  0   sin(0 10 50)
D1 in  out d
C1 out 0   100u
R1 out 0   1k
.model d d(is=1n rs=0.1)
`

const long = ".tran 1u 0.5 0 1u"

func BenchmarkParse(b *testing.B) {
	for b.Loop() {
		must[*Circuit](b)(Parse(context.Background(), filter, nil)).Close()
	}
}

func BenchmarkOperatingPoint(b *testing.B) {
	circuit := parse(b, filter+".op\n")
	for b.Loop() {
		must[*Results](b)(circuit.Run(context.Background(), "", nil)).Close()
	}
}

func BenchmarkValue(b *testing.B) {
	op := must[*Analysis](b)(run(b, parse(b, filter), "op").Analysis("op"))
	for b.Loop() {
		must[float64](b)(op.Value("v(out)"))
	}
}

// The cost of a copy.
func BenchmarkCopy(b *testing.B) {
	tran := must[*Analysis](b)(run(b, parse(b, rectifier), long).Analysis("tran"))
	b.ReportMetric(float64(len(must[[]float64](b)(tran.Real("v(out)")))), "rows")
	for b.Loop() {
		must[[]float64](b)(tran.Real("v(out)"))
	}
}

func BenchmarkLongRun(b *testing.B) {
	circuit := parse(b, rectifier+long+"\n")
	for b.Loop() {
		results := must[*Results](b)(circuit.Run(context.Background(), "", nil))
		must[[]float64](b)(must[*Analysis](b)(results.Analysis("tran")).Real("v(out)"))
		results.Close()
	}
}

func BenchmarkLongRunInBlocks(b *testing.B) {
	circuit := parse(b, rectifier+long+"\n")
	for b.Loop() {
		rows := circuit.Rows(context.Background(), "", &RowsOptions{Discard: true})
		sum := 0.0
		for block := range rows.Blocks() {
			for row := range block.Count {
				sum += block.At(row, 1)
			}
		}
		must[*Results](b)(rows.Results()).Close()
		runtime.KeepAlive(sum)
	}
}

func BenchmarkSlice(b *testing.B) {
	live := closing[*Live](b)(parse(b, pin).Live(context.Background(), ".tran 100u 36000"))
	now := 0.0
	for b.Loop() {
		now += 1e-4
		if err := live.GoOn(context.Background(), now); err != nil {
			b.Fatal(err)
		}
	}
}

func BenchmarkSweepPoint(b *testing.B) {
	values := make([]float64, 1000)
	for index := range values {
		values[index] = float64(index + 1)
	}
	circuit := parse(b, filter+".op\n.meas op level find v(out)\n")
	results := closing[*Results](b)(circuit.Sweep(context.Background(), []Axis{{"r", values}}, "", nil))
	index := 0
	for b.Loop() {
		index = (index + 1) % results.Len()
		point := must[*Point](b)(results.Point(index))
		must[float64](b)(must[*Analysis](b)(point.Analysis("op")).Measurement("level"))
	}
}
