//! How often the files of a netlist are read.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, LoadContext, NetlistFiles, Session, grid};

const NETLIST: &str = "divider\n.param r=1k\n.include load.inc\nV1 in 0 10\nR1 in out {r}\n\
                       .op\n.meas op level find v(out)\n.end\n";

/// One file, which counts how often it is read.
#[derive(Debug, Default)]
struct Counted(AtomicUsize);

impl NetlistFiles for Counted {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_owned())
    }

    fn read(&self, _path: &Path) -> std::io::Result<Vec<u8>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(b"R2 out 0 {3*r}\n.save v(nowhere)\n".to_vec())
    }
}

#[test]
fn a_sweep_does_not_read_its_files_at_every_point() {
    let files = Arc::new(Counted::default());
    let count = || files.0.load(Ordering::Relaxed);
    let context = LoadContext { files: Arc::<Counted>::clone(&files), ..LoadContext::default() };
    let (session, loaded) = Session::parse_in("t.cir".into(), NETLIST.into(), &[], context);
    let session = session.unwrap();
    assert_eq!(count(), 1);

    let points = grid(&[("r".to_owned(), (1..=20).map(f64::from).collect())]).unwrap();
    let cancel = CancelToken::default();
    let settings = BatchSettings { jobs: 1, ..BatchSettings::new(&cancel) };
    session
        .run_points(&points, &settings, |outcome| {
            let level = outcome.analyses[0].measurements[0].value.clone().unwrap();
            assert!((level - 7.5).abs() < 1e-6, "{level}");
            // Messages are as those of the first time, with their texts.
            assert_eq!(outcome.diagnostics, loaded.diagnostics);
            assert_eq!(outcome.sources, loaded.sources);
            Ok(())
        })
        .unwrap();
    assert_eq!(count(), 2);

    let given = [("r".to_owned(), 5.0)];
    let (reloaded, _) = session.reload(&given, None, &cancel);
    assert_eq!(reloaded.unwrap().deck().parameters["r"], 5.0);
    assert_eq!(count(), 2);
}
