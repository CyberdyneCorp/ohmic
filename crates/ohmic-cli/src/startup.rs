//! The file `.spiceinit` beside a netlist, with which ngspice begins.
//!
//! Only `set ngbehavior=...` counts here. Netlists for other programs that are run with ngspice
//! often have their dialect there and nowhere else.

use std::path::Path;

use ohmic_base::Dialect;
use ohmic_session::decode;

const NAME: &str = ".spiceinit";

/// What the file says about the dialect.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Startup {
    pub(crate) dialect: Option<Dialect>,
    /// What to tell the user about the file.
    pub(crate) notes: Vec<String>,
}

impl Startup {
    /// Reads the file in the folder of the netlist, if there is one.
    pub(crate) fn beside(deck: &Path) -> Self {
        let folder = deck.parent().unwrap_or(Path::new(""));
        std::fs::read(folder.join(NAME)).map(|bytes| Self::read(&decode(bytes))).unwrap_or_default()
    }

    fn read(text: &str) -> Self {
        let mut startup = Self::default();
        let mut others = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['*', '#', '$', ';']) {
                continue;
            }
            match behavior(line) {
                Some(value) => match Dialect::from_behavior(value) {
                    Some(dialect) => startup.dialect = Some(dialect),
                    None => startup.notes.push(format!(
                        "`{NAME}` beside the netlist asks for the behavior `{value}`, which has no dialect here"
                    )),
                },
                None => others.push(line.split_whitespace().next().unwrap_or_default()),
            }
        }
        if let Some(dialect) = startup.dialect {
            let note = format!(
                "`{NAME}` beside the netlist chooses the dialect `{dialect}`; `--dialect` or \
                 `.options dialect=` change it"
            );
            startup.notes.push(note);
        }
        others.dedup();
        if !others.is_empty() {
            let names = others.join("`, `");
            startup.notes.push(format!("`{NAME}` has commands that are not read here: `{names}`"));
        }
        startup
    }
}

/// The value in `set ngbehavior=value`.
fn behavior(line: &str) -> Option<&str> {
    let line = line.split([';', '$']).next()?;
    let rest = line.strip_prefix("set")?.trim_start().strip_prefix("ngbehavior")?;
    let value = rest.trim_start().strip_prefix('=')?.trim();
    Some(value.trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_behavior_counts() {
        let read = |text| {
            let Startup { dialect, notes } = Startup::read(text);
            (dialect, notes.len())
        };
        assert_eq!(read("* set ngbehavior=lt\n\n"), (None, 0));
        assert_eq!(read("set ngbehavior=ltpsa\n"), (Some(Dialect::Pspice), 1));
        assert_eq!(read("  set ngbehavior = hsa ; for the PDK"), (Some(Dialect::Hspice), 1));
        assert_eq!(read("set ngbehavior=ki"), (None, 1));
        assert_eq!(
            read("set num_threads=8\nosdi a.osdi\nset ngbehavior=lta"),
            (Some(Dialect::Ltspice), 2)
        );
    }
}
