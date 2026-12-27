//! Files that the models of a netlist write, as with `$dumpvars` in Verilog.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use ohmic_results::FilePart;

/// Most files that are open at one time.
const MOST_FILES: usize = 100;

/// Writes the files that models name. Names count from the present directory, or from the one that
/// a script has changed to. Files of the netlist are never overwritten.
#[derive(Default)]
pub struct ModelFiles {
    directory: PathBuf,
    protected: Vec<PathBuf>,
    open: HashMap<PathBuf, (String, BufWriter<File>)>,
}

impl ModelFiles {
    /// Writes files, but none of `protected`.
    #[must_use]
    pub fn new(protected: Vec<PathBuf>) -> Self {
        Self { protected, ..Self::default() }
    }

    pub(crate) fn move_to(&mut self, directory: &Path) {
        directory.clone_into(&mut self.directory);
    }

    /// Takes a part of a file as [`Observer::file`](ohmic_results::Observer::file) does.
    pub fn take(&mut self, part: &FilePart<'_>) -> Result<(), String> {
        let path = self.directory.join(part.name);
        if part.is_first {
            let file = self.create(&path, part.instance)?;
            self.open.insert(path.clone(), (part.instance.to_owned(), BufWriter::new(file)));
        }
        let Some((_, file)) = self.open.get_mut(&path) else {
            return Err("it was closed before".to_owned());
        };
        file.write_all(part.text.as_bytes()).map_err(|error| error.to_string())
    }

    fn create(&mut self, path: &Path, instance: &str) -> Result<File, String> {
        let is_same =
            |known: &&PathBuf| *known == path || is_one_of(path, std::slice::from_ref(*known));
        if let Some(known) = self.open.keys().find(is_same).cloned() {
            if let Some((owner, _)) = self.open.get(&known).filter(|(owner, _)| owner != instance) {
                return Err(format!("`{owner}` writes a file with this name"));
            }
            // This writes what is held back, which must not come after the new beginning.
            self.open.remove(&known);
        }
        if self.open.len() >= MOST_FILES {
            return Err(format!("only {MOST_FILES} files can be open"));
        }
        if is_one_of(path, &self.protected) {
            return Err("that would destroy the netlist or the results".to_owned());
        }
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        options.open(path).map_err(|error| error.to_string())
    }

    /// Writes what is held back and closes all files.
    pub fn finish(&mut self) -> Result<(), String> {
        let mut result = Ok(());
        for (path, (_, mut file)) in self.open.drain() {
            if let Err(error) = file.flush() {
                result = Err(format!("cannot write `{}`: {error}", path.display()));
            }
        }
        result
    }
}

/// Whether the path leads to one of these files, by whatever name.
pub(crate) fn is_one_of(path: &Path, files: &[PathBuf]) -> bool {
    path.canonicalize().is_ok_and(|path| {
        files.iter().any(|file| file.canonicalize().is_ok_and(|file| file == path))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part<'a>(instance: &'a str, name: &'a str, is_first: bool, text: &'a str) -> FilePart<'a> {
        FilePart { instance, name, is_first, text }
    }

    #[test]
    fn files_have_one_owner_and_never_replace_the_netlist() {
        let directory = std::env::temp_dir().join(format!("ohmic-files-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let netlist = directory.join("a.cir");
        std::fs::write(&netlist, "title").unwrap();
        let mut files = ModelFiles::new(vec![netlist.clone()]);
        files.move_to(&directory);
        assert_eq!(files.take(&part("n1", "x.vcd", true, "a")), Ok(()));
        assert_eq!(files.take(&part("n1", "x.vcd", false, "b")), Ok(()));
        assert!(files.take(&part("n2", "x.vcd", true, "c")).unwrap_err().contains("`n1`"));
        assert!(files.take(&part("n2", "./x.vcd", true, "c")).unwrap_err().contains("`n1`"));
        assert!(files.take(&part("n2", "./a.cir", true, "c")).unwrap_err().contains("destroy"));
        assert!(files.take(&part("n2", "none/x.vcd", true, "c")).is_err());
        files.finish().unwrap();
        assert_eq!(std::fs::read_to_string(directory.join("x.vcd")).unwrap(), "ab");
        assert_eq!(std::fs::read_to_string(&netlist).unwrap(), "title");
        // A second analysis of the same run does so too, whatever the first one holds back.
        files.take(&part("n1", "y.vcd", true, "first")).unwrap();
        files.take(&part("n1", "y.vcd", true, "2")).unwrap();
        files.finish().unwrap();
        assert_eq!(std::fs::read_to_string(directory.join("y.vcd")).unwrap(), "2");
        // The next run begins the file anew.
        files.take(&part("n1", "x.vcd", true, "c")).unwrap();
        files.finish().unwrap();
        assert_eq!(std::fs::read_to_string(directory.join("x.vcd")).unwrap(), "c");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
