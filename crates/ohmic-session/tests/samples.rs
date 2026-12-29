//! Points of a sweep with other random values and other sections of libraries.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::CancelToken;
use ohmic_session::{
    BatchSettings, LoadContext, NetlistFiles, Sample, Session, Variation, product,
};

/// A library of two corners, which counts how often it is read.
#[derive(Debug, Default)]
struct Corners(AtomicUsize);

impl NetlistFiles for Corners {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        if path.ends_with("corners.lib") {
            Ok(path.to_owned())
        } else {
            Err(Error::from(ErrorKind::NotFound))
        }
    }

    fn read(&self, _: &Path) -> std::io::Result<Vec<u8>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(b".lib tt\n.param r=1k\n.endl\n.lib ss\n.param r=2k\n.endl\n".to_vec())
    }
}

const NETLIST: &str = "Current\n.lib corners.lib tt\n.param v=1 shared=agauss(1,0.1,1) twin={shared}\n\
    V1 a 0 {v}\nR1 a 0 {r*twin}\nV2 b 0 {v}\nR2 b 0 {r*twin}\nV3 c 0 {v}\nR3 c 0 {r*shared}\n\
    .op\n.meas op one find i(v1)\n.meas op two find i(v2)\n.meas op three find i(v3)\n.end\n";

fn session(files: &Arc<Corners>) -> Session {
    let context = LoadContext { files: Arc::<Corners>::clone(files), ..LoadContext::default() };
    let (session, loaded) =
        Session::parse_in("current.cir".into(), NETLIST.to_owned(), &[], context);
    session.unwrap_or_else(|| unreachable!("{:?}", loaded.diagnostics))
}

/// The three conductances at each point.
fn currents(session: &Session, points: &[Variation], jobs: usize) -> Vec<[f64; 3]> {
    let cancel = CancelToken::default();
    let settings = BatchSettings { jobs, ..BatchSettings::new(&cancel) };
    let mut found = Vec::new();
    session
        .run_points(points, &settings, |outcome| {
            let measured = &outcome.analyses[0].measurements;
            found.push([0, 1, 2].map(|at| -measured[at].value.clone().unwrap()));
            Ok(())
        })
        .unwrap();
    found
}

fn sample(number: u64) -> Variation {
    Variation { sample: Some(Sample { seed: Some(4), number }), ..Variation::default() }
}

fn corner(name: &str) -> Variation {
    let sections = vec![("tt".to_owned(), name.to_owned())];
    Variation { name: Some(name.to_owned()), sections, ..Variation::default() }
}

#[test]
fn a_sample_is_the_same_circuit_at_every_condition() {
    let session = session(&Arc::default());
    let hot = Variation::of_parameters(vec![("v".to_owned(), 2.0)]);
    let conditions = product(&[Variation::default(), hot], &[corner("tt"), corner("ss")]).unwrap();
    let samples: Vec<Variation> = (1..=20).map(sample).collect();
    let points = product(&conditions, &samples).unwrap();
    assert_eq!(points[7].to_string(), "ss: v=2, sample=2");
    let found = currents(&session, &points, 1);
    assert_eq!(found, currents(&session, &points, 3));
    let is_near = |a: f64, b: f64| (a / b - 1.0).abs() < 1e-6;
    for chip in found.chunks(4) {
        let [plain, high, slow, both] = chip else { unreachable!() };
        for at in 0..3 {
            assert!(is_near(high[at], 2.0 * plain[at]), "{chip:?}");
            assert!(is_near(slow[at], plain[at] / 2.0), "{chip:?}");
            assert!(is_near(both[at], plain[at]), "{chip:?}");
        }
        // What two devices share is equal, and each use of a random parameter is not.
        assert!(is_near(plain[0], plain[1]) && !is_near(plain[0], plain[2]), "{chip:?}");
    }
    let first = |chip: usize| found[4 * chip][0];
    assert!((1..20).all(|chip| !is_near(first(chip), first(chip - 1))));
}

#[test]
fn the_text_is_read_once_for_each_set_of_sections() {
    let files = Arc::default();
    let session = session(&files);
    let samples: Vec<Variation> = (1..=10).map(sample).collect();
    let points = product(&[corner("tt"), corner("ss")], &samples).unwrap();
    currents(&session, &points, 1);
    // Once to load the netlist, and once for each corner.
    assert_eq!(files.0.load(Ordering::Relaxed), 3);
}

#[test]
fn unknown_sections_are_errors() {
    let session = session(&Arc::default());
    let wrong = |old: &str, new: &str| Variation {
        sections: vec![(old.to_owned(), new.to_owned())],
        ..Variation::default()
    };
    let error = session.check_request(&[wrong("typical", "ss")], &[]).unwrap_err();
    assert_eq!(error.to_string(), "no `.lib` statement of the netlist reads a section `typical`");
    let (session, loaded) = session.at(&wrong("tt", "fs"));
    assert!(session.is_err());
    assert_eq!(loaded.unwrap().diagnostics[0].code, "E0403");
}
