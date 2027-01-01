# Result files

The crate `ohmic-results` writes and reads the files that `ohmic run -o` makes:

| Format | Write | Read | For |
| --- | --- | --- | --- |
| CSV | `CsvWriter` | Any program | Spreadsheets, scripts |
| Raw | `RawWriter`, `write_raw_table` | `read_raw` | ngspice, `ohmic plot`, waveform viewers |
| VCD | `VcdWriter`, `write_vcd` | `ohmic_base::vcd::Reader` | Digital signals for waveform viewers |
| Touchstone | `write_touchstone` | Not possible yet | S-parameters for other RF programs |

## A finished table

`replay` sends a table that is in memory to a writer. `select` reduces it to the signals that `.save`, `.print` and `.plot` name. If the whole table is not needed
any more, `select_from` does the same without a copy of the columns:

```rust
use ohmic_base::CancelToken;
use ohmic_results::{CsvWriter, read_raw, write_raw_table};
use ohmic_session::{BatchSettings, Session, replay, select};

const NETLIST: &str = "Two dividers
V1 a 0 0
R1 a b 1k
R2 b 0 1k
.dc V1 0 4 2
.print dc v(b)
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("divider.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let table = &points[0].analyses[0].tables[0];
    let table = select(table, &session.deck().saves)?.table;

    // `std::fs::File` in a `BufWriter` works in place of these vectors.
    let mut csv = Vec::new();
    replay(&table, &mut CsvWriter::new(&mut csv))?;
    let csv = String::from_utf8(csv)?;
    assert_eq!(csv.lines().next(), Some("v-sweep,v(b)"));
    assert_eq!(csv.lines().count(), 4);

    let mut raw = Vec::new();
    write_raw_table(&mut raw, &table)?;
    let plots = read_raw(&raw[..])?;
    assert_eq!(plots[0].plot_name, "DC transfer characteristic");
    assert_eq!(plots[0].table.columns, table.columns);
    Ok(())
}
```

Numbers in CSV have as many digits as it takes to read back the same number. Complex values become two columns, `re(...)` and `im(...)`.

## While the simulation runs

A writer is a [sink](running.md#rows-while-they-are-computed), so it can take the rows directly. This needs little memory, however
long the simulation is. `FilterSink` lets only some columns through, and `TeeSink` feeds several sinks:

```rust
use ohmic_base::CancelToken;
use ohmic_results::{
    CsvWriter, FilterSink, MemorySink, Missing, RawEncoding, RawWriter, Run, TeeSink, Warnings,
    read_raw,
};
use ohmic_session::Session;

const NETLIST: &str = "A sine through a filter
V1 in  0   sin(0 1 1k)
R1 in  out 1k
C1 out 0   100n
.tran 10u 5m
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("sine.cir".into(), NETLIST.to_owned(), &[]);
    let mut session = session.ok_or("the netlist has errors")?;
    let analysis = session.analyses()[0].clone();

    let path = std::env::temp_dir().join(format!("ohmic-sine-{}.raw", std::process::id()));
    let mut raw = RawWriter::create(&path, RawEncoding::Binary)?;
    let mut csv = Vec::new();
    let mut memory = MemorySink::default();

    let mut writer = CsvWriter::new(&mut csv);
    let mut only_output = FilterSink::new(&mut writer, vec!["v(out)".to_owned()], Missing::Fail);
    let mut all = TeeSink::new(vec![&mut raw, &mut only_output, &mut memory]);
    let mut warnings = Warnings::default();
    let cancel = CancelToken::default();
    session.run(&analysis, &mut Run { sink: &mut all, observer: &mut warnings, cancel: &cancel })?;
    // Reports an error of the disk, which dropping the writer would hide.
    raw.finish()?;

    let table = memory.into_tables().remove(0);
    assert!(csv.starts_with(b"time,v(out)\n"));
    let file = std::io::BufReader::new(std::fs::File::open(&path)?);
    assert_eq!(read_raw(file)?[0].table.columns, table.columns);
    std::fs::remove_file(&path)?;
    Ok(())
}
```

`RawWriter` goes back to the head of the file at the end, to write the number of rows. It therefore needs a file or something else that can
`Seek`; a network connection cannot. After a simulation that failed, `finish` leaves a file that can be read, with the rows up to that point.

`Session::run_point_into` does the same for all analyses of a netlist, as `ohmic run -o` does: your sink gets every row, and the outcome has the messages and the results of `.meas` and `.four`, whose columns are
all that stays in memory. Around your sink, `SelectSink` lets only the columns through that `.save`, `.print` and `.plot` name:

```rust
use ohmic_base::CancelToken;
use ohmic_results::CsvWriter;
use ohmic_session::{BatchSettings, SelectSink, Session, Variation};

const NETLIST: &str = "A sine through a filter
V1 in  0   sin(0 1 1k)
R1 in  out 1k
C1 out 0   100n
.tran 10u 5m
.save v(out)
.meas tran top max v(out)
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("sine.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;

    let mut csv = Vec::new();
    let mut rows = SelectSink::new(CsvWriter::new(&mut csv), session.deck().saves.clone());
    let cancel = CancelToken::default();
    let settings = BatchSettings::new(&cancel);
    let outcome = session.run_point_into(&Variation::default(), &settings, &mut rows)?;
    // The names in `.save` that a table lacks, for each table.
    let (_, missing) = rows.into_parts();
    assert!(missing[0].is_empty());

    assert!(outcome.analyses[0].measurements[0].value.is_ok());
    assert!(csv.starts_with(b"time,v(out)\n"));
    Ok(())
}
```

## Digital signals

`write_vcd` writes a transient table as a value change dump. The vectors of Verilog modules are in the deck, and
`Bus::parse` makes others:

```rust
use ohmic_base::CancelToken;
use ohmic_results::{Bus, BusTrace, Radix, VcdOptions, write_vcd};
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "Two clocks
V1 a 0 pulse(0 5 5n 1n 1n 9n 20n)
V2 b 0 pulse(0 5 5n 1n 1n 19n 40n)
A1 [a b] [q0 q1] input
.model input adc_bridge(in_low=1 in_high=4)
.tran 1n 50n
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("clocks.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let table = &points[0].analyses[0].tables[0];

    let options = VcdOptions::choose(&table.info, &session.deck().buses, &["q[1:0]"], &[])?;
    let mut file = Vec::new();
    write_vcd(table, &options, &mut file)?;
    assert!(String::from_utf8(file)?.contains("$var wire 2 ! q [1:0] $end"));

    // The same values without a file.
    let trace = BusTrace::of(&Bus::parse("q[1:0]", &table.info)?, table);
    let at = trace.at(20e-9).ok_or("before the first value")?;
    assert_eq!(Radix::Unsigned.write(trace.states(at)), "2");
    Ok(())
}
```

`VcdWriter` gives the same file piece by piece. `VcdOptions` also takes analog columns and a longer time unit.

## S-parameters

`write_touchstone` writes the table of an `.sp` analysis. The number of ports belongs into the extension of the file, as in `filter.s2p`:

```rust
use ohmic_base::CancelToken;
use ohmic_results::touchstone::{port_count, write_touchstone};
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "A low-pass filter between two ports
V1 in  0   portnum 1 z0 50
V2 out 0   portnum 2 z0 50
L1 in  out 100n
C1 out 0   40p
.sp dec 5 1meg 1g
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("filter.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let table = &points[0].analyses[0].tables[0];
    assert_eq!(port_count(table), 2);

    let mut file = Vec::new();
    write_touchstone(table, &mut file)?;
    let text = String::from_utf8(file)?;
    assert_eq!(text.lines().nth(1), Some("# Hz S RI R 50"));
    // A comment, the line above, and 5 points in each of 3 decades with both ends.
    assert_eq!(text.lines().count(), 2 + 16);
    Ok(())
}
```
