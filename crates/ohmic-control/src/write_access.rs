//! Where a netlist may write files.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// Where the scripts and the models of a netlist may write files.
#[derive(Clone, Debug)]
pub struct WriteAccess {
    /// The only folder for files, with those inside it. `None` allows every place.
    folder: Option<PathBuf>,
    /// Files that are never written.
    protected: Vec<PathBuf>,
}

impl Default for WriteAccess {
    /// Allows the present directory.
    fn default() -> Self {
        Self::below(".")
    }
}

impl WriteAccess {
    /// Allows a folder and those inside it.
    #[must_use]
    pub fn below(folder: impl Into<PathBuf>) -> Self {
        Self { folder: Some(folder.into()), protected: Vec::new() }
    }

    /// Allows the folder of a netlist. A name without a folder, such as `-` for standard input,
    /// stands for the present directory.
    #[must_use]
    pub fn beside(netlist: &Path) -> Self {
        match netlist.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => Self::below(folder),
            _ => Self::default(),
        }
    }

    /// Allows every place that the user may write to.
    #[must_use]
    pub const fn anywhere() -> Self {
        Self { folder: None, protected: Vec::new() }
    }

    /// The same without these files, which stay as they are.
    #[must_use]
    pub fn except(mut self, files: impl IntoIterator<Item = PathBuf>) -> Self {
        self.protected.extend(files);
        self
    }

    /// Opens a file for writing, if that is allowed.
    pub fn open(&self, path: &Path, append: bool) -> Result<File, String> {
        self.check(path)?;
        let mut options = OpenOptions::new();
        options.create(true).write(true).append(append).truncate(!append);
        options.open(path).map_err(|error| error.to_string())
    }

    fn check(&self, path: &Path) -> Result<(), String> {
        if is_one_of(path, &self.protected) {
            return Err("that would destroy the netlist or the results".to_owned());
        }
        let Some(folder) = &self.folder else { return Ok(()) };
        let target = target(path).map_err(|error| error.to_string())?;
        let folder = folder.canonicalize().map_err(|error| error.to_string())?;
        // Scripts send there what nobody wants to see.
        if target.starts_with(folder) || target == Path::new("/dev/null") {
            return Ok(());
        }
        Err("it is outside the folder of the netlist, which needs `ohmic run --allow-write`"
            .to_owned())
    }
}

/// The file that opening `path` reaches, which need not exist yet. Links are followed; one that
/// leads nowhere is an error, because opening it would create a file in another place.
fn target(path: &Path) -> std::io::Result<PathBuf> {
    let Some(name) = path.file_name().filter(|_| path.symlink_metadata().is_err()) else {
        return path.canonicalize();
    };
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    Ok(folder.unwrap_or_else(|| Path::new(".")).canonicalize()?.join(name))
}

/// Whether the path leads to one of these files, by whatever name. A hard link is such a name on
/// Unix; other systems do not tell. Devices such as `/dev/null` do not count, as they keep nothing.
#[must_use]
pub fn is_one_of(path: &Path, files: &[PathBuf]) -> bool {
    if !path.is_file() {
        return false;
    }
    identity(path)
        .is_ok_and(|own| files.iter().any(|file| identity(file).is_ok_and(|other| other == own)))
}

/// What all names of a file have in common.
#[cfg(unix)]
fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    path.metadata().map(|found| (found.dev(), found.ino()))
}

#[cfg(not(unix))]
fn identity(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two folders beside each other, `own` and `other`.
    fn folders(name: &str) -> PathBuf {
        let top = std::env::temp_dir().join(format!("ohmic-{name}-{}", std::process::id()));
        std::fs::create_dir_all(top.join("own/inner")).unwrap();
        std::fs::create_dir_all(top.join("other")).unwrap();
        top
    }

    #[test]
    fn files_stay_below_the_folder_of_the_netlist() {
        let top = folders("access");
        let own = WriteAccess::beside(&top.join("own/a.cir"));
        for name in ["own/x", "own/inner/x", "other/../own/y"] {
            assert!(own.open(&top.join(name), false).is_ok(), "{name}");
        }
        for name in ["x", "other/x", "own/../x", "own/inner/../../other/x", "own-too"] {
            let error = own.open(&top.join(name), false).unwrap_err();
            assert!(error.contains("--allow-write"), "{name}: {error}");
            assert!(!top.join(name).exists(), "{name}");
        }
        assert!(own.open(&top.join("none/x"), false).is_err());
        assert!(own.open(&top.join("own/inner"), false).is_err());
        assert!(WriteAccess::anywhere().open(&top.join("other/x"), false).is_ok());
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_name_without_a_folder_stands_for_the_present_directory() {
        for netlist in ["-", "a.cir"] {
            let own = WriteAccess::beside(Path::new(netlist));
            assert_eq!(own.check(Path::new("x")), Ok(()));
            assert!(own.check(Path::new("../x")).unwrap_err().contains("--allow-write"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_do_not_lead_out_of_the_folder() {
        use std::os::unix::fs::symlink;
        let top = folders("links");
        std::fs::write(top.join("other/old"), "old").unwrap();
        symlink(top.join("other/old"), top.join("own/file")).unwrap();
        symlink(top.join("other/new"), top.join("own/nothing")).unwrap();
        symlink(top.join("other"), top.join("own/folder")).unwrap();
        symlink(top.join("own/inner"), top.join("own/inside")).unwrap();
        let own = WriteAccess::below(top.join("own"));
        for name in ["file", "nothing", "folder/x"] {
            assert!(own.open(&top.join("own").join(name), false).is_err(), "{name}");
        }
        assert!(own.open(&top.join("own/inside/x"), false).is_ok());
        assert!(own.open(Path::new("/dev/null"), false).is_ok());
        assert_eq!(std::fs::read_to_string(top.join("other/old")).unwrap(), "old");
        assert_eq!(std::fs::read_dir(top.join("other")).unwrap().count(), 1);
        std::fs::remove_dir_all(&top).unwrap();
    }
}
