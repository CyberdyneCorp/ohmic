# Sweeps

A sweep simulates many variants of one circuit. Each variant is a `Variation`: the parameters and devices that differ from the netlist.
Several processor cores work on them at once, and the results do not depend on how many.

## One variant

`at` gives the session of a variant. It compiles the netlist again, so everything that is computed from a parameter
follows. `alter` changes one value of one device in the compiled circuit, which is faster and leaves expressions alone.

```rust
use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, DeviceSetting, Session, Variation};

const NETLIST: &str = "A divider of two equal parts
.param r=1k
V1 in  0   12
R1 in  out {r}
R2 out 0   {r}
.op
.meas op level find v(out)
.meas op current find i(v1)
.end
";

/// The two measurements.
fn measure(session: &Session) -> Result<[f64; 2], Box<dyn std::error::Error>> {
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let [level, current] = &points[0].analyses[0].measurements[..] else {
        return Err("two measurements were expected".into());
    };
    Ok([level.value.clone()?, current.value.clone()?])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("divider.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let is_near = |value: f64, expected: f64| (value - expected).abs() < 1e-6;

    // Both resistors follow the parameter.
    let (larger, _) = session.at(&Variation::of_parameters(vec![("r".to_owned(), 3e3)]));
    let [level, current] = measure(&larger?)?;
    assert!(is_near(level, 6.0) && is_near(current, -2e-3));

    // Only this resistor changes. Its parameter `r` is the resistance.
    let mut altered = session.clone();
    altered.alter(&DeviceSetting {
        instance: "r2".to_owned(),
        parameter: "r".to_owned(),
        value: 3e3,
    })?;
    let [level, _] = measure(&altered)?;
    assert!(is_near(level, 9.0));
    Ok(())
}
```

Names are in lower case. A device in a subcircuit has its path before its name, as in `x1.r2`. The value of a source is `dc`, that of a
capacitor `c` and that of an inductor `l`.

`at` is for a point of a sweep. `reload` gives a session with values that stay, also in every `.alter` block, and can replace the analyses
of the netlist. Both compile the netlist again. Its text and files are read again only the first time, so that a netlist with
large libraries needs less time after that.

## Many variants

`run_points` takes a list of variants and a function that receives the results. `grid` makes every combination of some values:

```rust
use ohmic_base::CancelToken;
use ohmic_session::{BatchObserver, BatchSettings, Session, grid, linear_values};

const NETLIST: &str = "Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
.end
";

/// Shows how far the sweep is. The calls come from several threads.
struct Display;

impl BatchObserver for Display {
    fn finished(&self, done: usize, total: usize) {
        eprintln!("{done} of {total}");
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("load.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;

    // The first parameter varies fastest.
    let points = grid(&[
        ("load".to_owned(), linear_values(10.0, 100.0, 10.0)?),
        ("supply".to_owned(), vec![5.0, 10.0]),
    ])?;
    assert_eq!(points.len(), 20);

    let cancel = CancelToken::default();
    let settings = BatchSettings {
        jobs: 0, // One thread for each core.
        observer: &Display,
        ..BatchSettings::new(&cancel)
    };
    let mut best = (String::new(), 0.0);
    session.run_points(&points, &settings, |outcome| {
        if let Some(error) = outcome.failure() {
            eprintln!("{}: {error}", outcome.variation);
            return Ok(());
        }
        let measurements = &outcome.analyses[0].measurements;
        if let Some(Ok(power)) = measurements.iter().find(|m| m.name == "power").map(|m| &m.value)
            && *power > best.1
        {
            best = (outcome.variation.to_string(), *power);
        }
        Ok(())
    })?;

    // A load takes the most power when it equals the resistance of the source.
    assert_eq!(best.0, "load=50, supply=10");
    assert!((best.1 - 0.5).abs() < 1e-6);
    Ok(())
}
```

- Results arrive in the order of the list and on the thread that called `run_points`. Only a few points for each thread are in memory at
  a time, so a large sweep does not fill it, as long as your function keeps only what it needs.
- A point that fails is delivered with its error, and the others still run. An error from your function ends the sweep.
- `BatchSettings { analyses: &names, .. }` runs only some of the analyses.
- `linear_values` includes the end in spite of rounding. A sweep has at most 1,000,000 points.
- `run_all` runs the `.step` statements of the netlist in the same way, but keeps every result. `session.step_points()`
  gives their list, and `product` combines two lists.

## Random variants

In a **Monte Carlo** analysis the parts get random values within their tolerance, to see how far the circuit can be off:

```rust
use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Session, Spread, Tolerance, monte_carlo};

const NETLIST: &str = "A divider of resistors with a tolerance
.param upper=1k lower=1k
V1 in  0   10
R1 in  out {upper}
R2 out 0   {lower}
.op
.meas op level find v(out)
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("tolerance.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;

    // Every value within 5 % of 1 kOhm is as likely as any other.
    let tolerance = |parameter: &str| Tolerance {
        parameter: parameter.to_owned(),
        nominal: 1e3,
        spread: Spread::Uniform(50.0),
    };
    let seed = 7;
    let points = monte_carlo(&[tolerance("upper"), tolerance("lower")], 500, seed)?;

    let cancel = CancelToken::default();
    let mut levels = Vec::new();
    session.run_points(&points, &BatchSettings::new(&cancel), |outcome| {
        levels.extend(outcome.analyses[0].measurements[0].value.clone().ok());
        Ok(())
    })?;

    assert_eq!(levels.len(), 500);
    let mean = levels.iter().sum::<f64>() / 500.0;
    let farthest = levels.iter().map(|level| (level - 5.0).abs()).fold(0.0, f64::max);
    assert!((mean - 5.0).abs() < 0.02);
    // At worst one resistor is 5 % high and the other 5 % low.
    assert!(farthest > 0.2 && farthest <= 0.2501);
    Ok(())
}
```

The values depend only on the seed, the number of the run and the tolerances. The same call gives the same circuits again, and
asking for more runs keeps the first ones. `Spread::Gaussian` takes a standard deviation. It has no limits, so a wide one can
make a resistance negative.

Netlists can also say themselves what is random, with functions such as `agauss`. `Variation::sample` then chooses the circuit: the
same number gives the same one, also with other parameters or at another temperature. `Variation::sections` takes other sections of the libraries.

## Limits and yield

`ohmic_session::verify` runs a [specification](../guide/specifications.md) and compares the measurements with limits:

```rust
use ohmic_base::CancelToken;
use ohmic_session::LoadContext;
use ohmic_session::verify::{Specification, Verdict, VerifySettings};

const NETLIST: &str = "A divider of resistors with a tolerance
V1 in  0   10
R1 in  out {agauss(1k, 10, 1)}
R2 out 0   {agauss(1k, 10, 1)}
.op
.meas op level find v(out)
.end
";
const LIMITS: &str = ".netlist tolerance.cir
.limit level target=5 tol=2% unit=V
.samples 1000 yield=95%
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("tolerance-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("tolerance.cir"), NETLIST)?;

    let specification = Specification::parse(folder.join("limits.spec"), LIMITS.to_owned())
        .map_err(|messages| format!("{:?}", messages.diagnostics))?;
    let (verification, messages) = specification.load(LoadContext::default());
    let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;

    let cancel = CancelToken::default();
    let report = verification.run(VerifySettings::new(&cancel))?;
    assert_eq!(report.verdict, Verdict::Pass);

    // The level varies by 35 mV, and the limit is 100 mV away: 99.53 % are good.
    let samples = report.overall.ok_or("there are samples")?;
    assert_eq!(samples.total, 1000);
    assert!(samples.interval.low < 0.9953 && samples.interval.high > 0.9953);
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}
```

- `specification.load` reads the netlist and checks every name. Its messages have places in the specification as well as in the netlist.
- A limit that is missed, and a point that does not converge, are results and not errors.
- `VerifySettings { watch, .. }` takes a function that receives every point with all its results. Without it, only counts, means and the worst
  results stay in memory.

## Finding values

`Verification::optimize` looks for values of the `.variable`s of a specification that keep its limits, as [`ohmic optimize`](../guide/optimization.md) does:

```rust
use ohmic_base::CancelToken;
use ohmic_session::LoadContext;
use ohmic_session::optimize::OptimizeSettings;
use ohmic_session::verify::Specification;

const NETLIST: &str = "A divider
.param r1=1k r2=1k
V1 in  0   10
R1 in  out {r1}
R2 out 0   {r2}
.op
.meas op level find v(out)
.end
";
const LIMITS: &str = ".netlist parts.cir
.variable r1 min=1k max=10k series=E24
.variable r2 min=1k max=10k series=E24
.limit level target=3.3 tol=1% unit=V
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("parts-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("parts.cir"), NETLIST)?;

    let specification = Specification::parse(folder.join("parts.spec"), LIMITS.to_owned())
        .map_err(|messages| format!("{:?}", messages.diagnostics))?;
    let (verification, messages) = specification.load(LoadContext::default());
    let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;

    let cancel = CancelToken::default();
    let optimum = verification.optimize(OptimizeSettings::new(&cancel))?;
    assert!(optimum.is_good(&verification));
    let (r1, r2) = (optimum.values[0], optimum.values[1]);
    assert!((10.0 * r2 / (r1 + r2) - 3.3).abs() < 0.033);
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}
```

`Verification::variation` turns the values into a `Variation`, to run the netlist with them.

## Parts that matter, and faults

`Verification::rank` and `Verification::faults` do what [`ohmic rank` and `ohmic faults`](../guide/what-if.md) do. Load the specification as above:

```rust
use ohmic_base::CancelToken;
use ohmic_session::LoadContext;
use ohmic_session::faults::{FaultSettings, Outcome};
use ohmic_session::rank::RankSettings;
use ohmic_session::verify::Specification;

const NETLIST: &str = "A divider
V1 in  0   10
R1 in  out 3k
R2 out 0   1k
.op
.meas op level find v(out)
.end
";
const LIMITS: &str = ".netlist halves.cir
.tolerance r1 tol=5%
.tolerance r2 tol=1%
.limit level target=2.5 tol=5% unit=V
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("faults-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("halves.cir"), NETLIST)?;

    let specification = Specification::parse(folder.join("halves.spec"), LIMITS.to_owned())
        .map_err(|messages| format!("{:?}", messages.diagnostics))?;
    let (verification, messages) = specification.load(LoadContext::default());
    let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;

    let cancel = CancelToken::default();
    let ranking = verification.rank(RankSettings::new(&cancel))?;
    let largest = &ranking.measurements[0].places[0].effects[0];
    assert_eq!(ranking.sources[largest.source].name, "r1");

    let report = verification.faults(FaultSettings::new(&cancel))?;
    // Both resistors open and shorted.
    assert_eq!(report.faults.len(), 4);
    assert_eq!(report.count(Outcome::Missed), 4);
    assert_eq!(report.unnoticed().count(), 0);
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}
```

A single change without a specification is `Variation::parts`, for `Session::run_points`. `Session::inventory` lists the parts.

## Speed

- Points run side by side, but one point runs on one thread, apart from `.hb` and `.pss` in large circuits.
- A change of `parameters` compiles the netlist again for every point. In a large netlist with a short analysis,
  `Variation::of_device` is faster.
- `BatchSettings::solver` solves operating points on a GPU, with the crate `ohmic-gpu`. See [its state](../gpu.md); so far no benchmark has shown
  where that is faster.
- In a WebAssembly module there are no threads, so points run one after another.
