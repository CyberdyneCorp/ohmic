//! Graphical terminal interface built on Termite.

use std::path::Path;

/// Opens the interface on the netlist at `path` and returns when the user quits.
pub fn run(_path: &Path) -> Result<(), termite::Error> {
    Ok(())
}
