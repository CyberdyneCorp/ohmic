# Loading netlists

Before Ohmic can simulate a circuit it compiles the netlist. This page shows where the text can come from, how to change its
parameters, and what you learn about mistakes.

| Function | Reads |
| --- | --- |
| `Session::open` | A file |
| `Session::parse` | Text that your program holds |
| `Session::open_in`, `Session::parse_in` | The same, with a [`LoadContext`](#files-from-memory): other files, limits, a dialect |

All of them return two values. The first is the `Session`, or `None` if the netlist has errors. The second is a
`Loaded`, with the messages and the texts that were read.

## Messages with their place

A **diagnostic** is a message about the text. It is an error, which prevents a session, or a warning, which does not. It has a
code that stays the same between versions, and a `span`, the range of text that it is about:

```rust
use ohmic_session::{Loaded, Session};

const NETLIST: &str = "A netlist with a mistake
V1 in  0   5
R1 in  out 1k5
R2 out 0   1k
.op
.end
";

/// One line for each message, as compilers write them.
fn messages(loaded: &Loaded) -> Vec<String> {
    let describe = |diagnostic: &ohmic_base::Diagnostic| {
        let source = &loaded.sources[diagnostic.span.source.0 as usize];
        let (line, column) = diagnostic.span.line_column(&source.text);
        let help = diagnostic.help.as_deref().map(|help| format!(" ({help})")).unwrap_or_default();
        format!("{}:{line}:{column}: {diagnostic}{help}", source.path.display())
    };
    loaded.diagnostics.iter().map(describe).collect()
}

fn main() {
    let (session, loaded) = Session::parse("mistake.cir".into(), NETLIST.to_owned(), &[]);

    assert!(session.is_none());
    assert_eq!(
        messages(&loaded)[0],
        "mistake.cir:3:12: error[E0202]: `1k5` is neither a number nor a parameter \
         (write `1.5k`; a letter cannot stand for the decimal point)"
    );
}
```

`loaded.sources` has the netlist first and then every file that it includes, so the same function works for a mistake in a
library. Show the warnings of a session that did load, too: they name what has no effect.

`loaded.notes` has sentences that are no warnings but worth a line: which Verilog-A source took the place of a [compiled model](../guide/verilog-a.md#compiled-models). The commands `osdi` and `pre_osdi` in a `.control`
script count for the circuit, although a `Session` does not run scripts. The file `.spiceinit` is not read; `folders` and `models_at_hand` of a `LoadContext` take what such a file gives, and `compiled_models` and `source_of`
find the source for a name in it. Variables such as `$PDK_ROOT` need a function in `variable`, for example `|name| std::env::var(name).ok()`.

`session.check_measures()` finds `.meas` statements that no analysis can satisfy, without simulating.

## Parameters from outside

The last argument of `parse` and `open` replaces values of `.param` statements. Everything that is computed from them
follows:

```rust
use ohmic_session::Session;

const NETLIST: &str = "A filter for a chosen frequency
.param cutoff=1k r=10k c={1/(2*pi*r*cutoff)}
V1 in  0   ac 1
R1 in  out {r}
C1 out 0   {c}
.ac dec 10 10 100k
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let given = [("cutoff".to_owned(), 5e3)];
    let (session, _) = Session::parse("filter.cir".into(), NETLIST.to_owned(), &given);
    let session = session.ok_or("the netlist has errors")?;

    let capacitance = session.deck().parameters["c"];
    assert!((capacitance - 3.183e-9).abs() < 1e-12);

    // A name that the netlist does not have is an error, not a new parameter.
    let given = [("cutof".to_owned(), 5e3)];
    let (session, loaded) = Session::parse("filter.cir".into(), NETLIST.to_owned(), &given);
    assert!(session.is_none());
    assert_eq!(loaded.diagnostics[0].message, "the netlist has no parameter `cutof` to override");
    Ok(())
}
```

- Write names in lower case. Values are plain numbers; `ohmic_base::parse_number` turns text such as `4.7k` into one.
- The name `temper` stands for the temperature of the circuit in degrees Celsius.
- For many values of a parameter, use a [sweep](sweeps.md) in place of a loop around `parse`.

## Files from memory

`.include`, `.lib` and `.hdl` read files. By default these are any files that your program may read. An implementation of `NetlistFiles`
replaces the file system, for example with texts that came over a network or are built into the program:

```rust
use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_session::context::plain_path;
use ohmic_session::{LoadContext, LoadLimits, NetlistFiles, Session};

/// Files that exist only in this program.
#[derive(Debug)]
struct Memory(HashMap<PathBuf, String>);

impl NetlistFiles for Memory {
    // Two paths to the same file must give the same answer.
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        // Refuses absolute paths and `..`.
        plain_path(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let text = self.0.get(path).ok_or(Error::new(ErrorKind::NotFound, "no such file"))?;
        Ok(text.clone().into_bytes())
    }
}

const NETLIST: &str = "A diode from a library
.include models/diodes.lib
V1 in  0   5
R1 in  out 1k
D1 out 0   small
.op
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let library = ".model small d(is=2n n=1.8 rs=0.5)\n".to_owned();
    let files = Memory(HashMap::from([("models/diodes.lib".into(), library)]));
    let context = LoadContext {
        files: Arc::new(files),
        limits: LoadLimits { elements: 10_000, ..LoadLimits::default() },
        ..LoadContext::default()
    };

    let (session, _) =
        Session::parse_in("main.cir".into(), NETLIST.to_owned(), &[], context.clone());
    assert!(session.is_some());

    // Nothing else can be reached.
    let curious = NETLIST.replace("models/diodes.lib", "/etc/passwd");
    let (session, loaded) = Session::parse_in("main.cir".into(), curious, &[], context);
    assert!(session.is_none());
    assert_eq!(
        loaded.diagnostics[0].message,
        "cannot read `/etc/passwd`: only relative paths are allowed here"
    );
    Ok(())
}
```

For compiled models whose source is in another folder, `folders_in` tells which folders one has. `ohmic_session::context::folders_among` answers it from a list of names. Without it only `verilog-a/part.va` is found, and not
`verilog-a/part/part.va`.

### Netlists from strangers

For a netlist that you do not trust, use a `LoadContext` with all of these:

- `files` of your own, as above.
- `limits` for the numbers of statements, elements, includes and `.step` values, for how much code models read again from
  the same files, for models in Verilog-A in `models`, and for
  [digital and mixed modules](../guide/verilog.md#bounds) in `modules`. They bound what loading costs, not how long a simulation takes.
- A copy of a `CancelToken` in `cancel`, which ends loading when it takes too long. Another one ends the
  [simulation](running.md#stop-a-simulation).

Results can fill the memory as well: a `.tran` with a tiny step produces rows without end. A [sink](running.md#rows-while-they-are-computed)
that refuses more rows prevents that. The [HTTP server](../guide/server.md#what-a-netlist-may-do) does all this for you.

## Other dialects

`LoadContext { dialect: Some(Dialect::Pspice), ..LoadContext::default() }` reads the netlist as PSpice does. There are also
`Hspice` and `Ltspice`. Without a choice, `.options dialect=` in the netlist decides, or else it is the language of ngspice. See
[dialects](../guide/dialects.md).

## Scripts are not run

A session leaves `.control` scripts out and gives the warning `W0101`, unless they have only `osdi` and `pre_osdi`. The lines are in `loaded.script`. The crate `ohmic-control`
can run them.
