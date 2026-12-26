# Ohmic as a library

Ohmic is made of Rust crates, and its command line program is only one user of them. Your own program can load a netlist, run
it and read the results as numbers.

## Add it to a project

The crates are not on crates.io. Take them from the repository:

```toml
[dependencies]
ohmic-base = { git = "https://github.com/CyberdyneCorp/ohmic" }
ohmic-session = { git = "https://github.com/CyberdyneCorp/ohmic" }
```

They need Rust 1.88 or later. The interface is young and may change with every version, so name a commit with
`rev = "..."` in a project that must keep building.

## A first program

This divider has 9 V at its top, and a third of it at the output:

```rust
use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "A voltage divider
V1 in  0   9
R1 in  out 2k
R2 out 0   1k
.op
.meas op third find v(out)
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Messages use the path, and files that the netlist includes are looked for beside it.
    let (session, loaded) = Session::parse("divider.cir".into(), NETLIST.to_owned(), &[]);
    let Some(session) = session else {
        return Err(format!("{:?}", loaded.diagnostics).into());
    };

    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let output = &points[0].analyses[0].measurements[0];

    assert_eq!(output.name, "third");
    assert!((output.value.clone()? - 3.0).abs() < 1e-6);
    Ok(())
}
```

- `Session::parse` reads the text. If it has errors there is no session, and `loaded.diagnostics` says what is wrong and
  where.
- `run_all` performs every analysis of the netlist. Its answer has one entry for each point of a `.step` sweep, or a
  single one without a sweep.
- `CancelToken` can stop a simulation from another thread.

## Pages

- [API](https://cyberdynecorp.github.io/ohmic/docs/library/api/): every public type and function of the crates.

Programs in other languages can use the [simulation server](../guide/server.md) over HTTP, or start the
[command line program](../guide/command-line.md) with `--json`. There is no interface for C or Python yet.
