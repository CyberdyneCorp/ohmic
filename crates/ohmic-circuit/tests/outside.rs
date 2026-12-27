//! Models from outside the program, with a host that needs no real files.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::sync::{Arc, Mutex};

use ohmic_base::{SimError, SimResult};
use ohmic_circuit::{Loaded, load};
use ohmic_device::outside::{Allowance, COPIES, ModelHost, ModelLibrary, install};
use ohmic_device::{DeviceBatch, ElementSpec, Layout, Options, ParamValue};

/// Offers the models that the name of a file lists, separated by `+`.
struct FakeHost;

struct FakeLibrary(Vec<String>);

/// The elements that libraries were asked to build.
static BUILT: Mutex<Vec<ElementSpec>> = Mutex::new(Vec::new());

impl ModelHost for FakeHost {
    fn open(&self, path: &Path) -> Result<Option<Arc<dyn ModelLibrary>>, String> {
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.contains('.') {
            return Ok(None);
        }
        if name == "broken" {
            return Err("it is broken".to_owned());
        }
        Ok(Some(Arc::new(FakeLibrary(name.split('+').map(str::to_owned).collect()))))
    }
}

impl ModelLibrary for FakeLibrary {
    fn kinds(&self) -> Vec<String> {
        self.0.clone()
    }

    fn build(
        &self,
        elements: &[ElementSpec],
        _: &Options,
        _: &mut dyn Layout,
        _: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        BUILT.lock().unwrap().extend_from_slice(elements);
        match elements.iter().find(|spec| spec.name == "nbad") {
            Some(spec) => Err(SimError::Device {
                instance: spec.name.clone(),
                message: "the model does not like it".to_owned(),
            }),
            None => Ok(Vec::new()),
        }
    }
}

fn compile(body: &str) -> Loaded {
    install(Box::new(FakeHost));
    load("/nowhere/deck.cir".into(), format!("title\n{body}\n"), &[])
}

/// The code and message of every diagnostic.
fn problems(body: &str) -> Vec<String> {
    let found = compile(body).diagnostics;
    found.iter().map(|found| format!("{} {}", found.code, found.message)).collect()
}

#[test]
fn elements_reach_the_library_with_all_their_parameters() {
    let body = ".hdl \"alpha+beta\"\n.hdl gamma\n.model one Alpha size=2 mode=\"fast\"\n\
                .model two gamma\n.subckt cell x\nNsub x y 0 one m=2\n.ends\nXc a cell m=3\n\
                Nfirst a b c d two any={1+1} list=(1,2)\nR1 a 0 1\n.op";
    let loaded = compile(body);
    assert!(loaded.deck.is_some() && loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let built = BUILT.lock().unwrap().clone();
    let element = |name: &str| built.iter().find(|spec| spec.name == name).unwrap();
    let inner = element("xc.nsub");
    let card = inner.model.as_ref().unwrap();
    assert_eq!((card.kind.as_str(), inner.terminals.len()), ("alpha", 3));
    let value = |spec: &ElementSpec, name: &str| {
        spec.params.iter().find(|(known, _)| *known == name).map(|(_, value)| value.clone())
    };
    assert_eq!(value(inner, "m"), Some(ParamValue::Number(2.0)));
    assert_eq!(value(inner, COPIES), Some(ParamValue::Number(3.0)));
    let first = element("nfirst");
    assert_eq!(first.terminals.len(), 4);
    assert_eq!(value(first, COPIES), None);
    assert_eq!(value(first, "any"), Some(ParamValue::Number(2.0)));
    assert_eq!(value(first, "list"), Some(ParamValue::List(vec![1.0, 2.0])));
}

#[test]
fn problems_with_files_are_reported_at_the_statement() {
    let circuit = "R1 a 0 1\nN1 a 0 m\n.model m other\n.op";
    let broken = problems(&format!(".hdl broken\n{circuit}"));
    assert_eq!(broken, ["E0406 cannot load `/nowhere/broken`: it is broken"]);
    let twice = problems(".hdl one\n.hdl 'one+two'\nR1 a 0 1\n.op");
    assert_eq!(twice, ["E0406 `/nowhere/one+two` has the model `one`, as another file does"]);
    assert_eq!(problems(".hdl one\n.hdl one\nR1 a 0 1\n.op"), [""; 0]);
    let hidden = problems(".hdl npn\nR1 a 0 1\n.op");
    assert_eq!(hidden, ["W0402 the model `npn` of `/nowhere/npn` is hidden by the built-in one"]);
    let nameless = problems(".hdl\nR1 a 0 1\n.op");
    assert_eq!(nameless.len(), 1, "{nameless:?}");
}

/// `N` is a digital input in PSpice, but with a library it can be both.
#[test]
fn compiled_models_work_in_the_dialect_of_pspice() {
    let body = ".options dialect=pspice\n.hdl delta\n.model m delta\n.model io uio()\n\
                .model in dinput(s0name=0 s0rlo=1 s0rhi=1 s1name=1 s1rlo=1 s1rhi=1 \
                s2name=X s2rlo=1 s2rhi=1 s3name=R s3rlo=1 s3rhi=1 s4name=F s4rlo=1 s4rhi=1 \
                s5name=Z s5rlo=1 s5rhi=1)\n\
                Nboth a 0 m\nN2 a 0 a in dgtlnet=$D_HI io\nR1 a 0 1\n.op";
    assert_eq!(problems(body), [""; 0]);
    assert!(BUILT.lock().unwrap().iter().any(|spec| spec.name == "nboth"));
}

#[test]
fn wrong_elements_are_reported() {
    let of = |element: &str| problems(&format!(".hdl one\n.model m one\n{element}\nR1 a 0 1\n.op"));
    for (element, part) in [
        ("N1 a 0 other", "other"),
        ("N1 m", "E0602"),
        ("N1 a 0 m x(1)=2", "`x(...)` is not a parameter"),
        ("Nbad a 0 m", "the model does not like it"),
        ("D1 a 0 m", "m"),
    ] {
        let found = of(element);
        assert!(found.len() == 1 && found[0].contains(part), "{element}: {found:?}");
    }
    let unloaded = problems(".model m d\nN1 a 0 m\nR1 a 0 1\n.op");
    assert!(
        unloaded[0].contains("needs a model from a file, and `.hdl` names none"),
        "{unloaded:?}"
    );
}
