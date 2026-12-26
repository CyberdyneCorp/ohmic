//! Which parameters a release of BSIM4 has, and which take over the value of
//! another one.
//!
//! Derived from `b4.c` and `b4set.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0 of
//! the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_device::{BuildWarning, ElementSpec, ModelCard, ParamSet};

use crate::version::Bsim4;

/// Parameters that came with a release. An `*` stands for all four names of a
/// parameter that depends on the size.
const ADDED: [(Bsim4, &[&str]); 3] = [
    (
        Bsim4::V4_6,
        &[
            "ados",
            "bdos",
            "bg0sub",
            "cvchargemod",
            "dlcigd",
            "easub",
            "eot",
            "epsrgate",
            "epsrsub",
            "jtweff",
            "leffeot",
            "mtrlmod",
            "ni0sub",
            "njtsd",
            "njtsswd",
            "njtsswgd",
            "phig",
            "tbgasub",
            "tbgbsub",
            "tempeot",
            "tnjtsd",
            "tnjtsswd",
            "tnjtsswgd",
            "vddeot",
            "voffcvl",
            "weffeot",
            "*agisl",
            "*bgisl",
            "*cgisl",
            "*egisl",
            "*aigs",
            "*bigs",
            "*cigs",
            "*aigd",
            "*bigd",
            "*cigd",
            "*minvcv",
            "*ucs",
            "*ucste",
        ],
    ),
    (
        Bsim4::V4_7,
        &[
            "gidlmod",
            "mtrlcompatmod",
            "rnoic",
            "tnoic",
            "*dvtp2",
            "*dvtp3",
            "*dvtp4",
            "*dvtp5",
            "*rgidl",
            "*kgidl",
            "*fgidl",
            "*rgisl",
            "*kgisl",
            "*fgisl",
            "*tnfactor",
            "*teta0",
        ],
    ),
    // ngspice reads `tvoffcv` with 4.7 as well, but does not use it there.
    (Bsim4::V4_8, &["gidlclamp", "idovvds", "*ketac", "*tvoffcv"]),
];

/// Parameters that equal another one when they are not given. The order
/// matters where one of them stands for a third.
const INHERITED: [(&str, &str); 45] = [
    ("dsub", "drout"),
    ("*ketac", "*keta"),
    ("ckappad", "ckappas"),
    ("*agisl", "*agidl"),
    ("*bgisl", "*bgidl"),
    ("*cgisl", "*cgidl"),
    ("*egisl", "*egidl"),
    ("*rgisl", "*rgidl"),
    ("*kgisl", "*kgidl"),
    ("*fgisl", "*fgidl"),
    ("llc", "ll"),
    ("lwc", "lw"),
    ("lwlc", "lwl"),
    ("wlc", "wl"),
    ("wwc", "ww"),
    ("wwlc", "wwl"),
    ("dwc", "wint"),
    ("dwj", "dwc"),
    ("dlcig", "lint"),
    ("dlcigd", "dlcig"),
    ("dmci", "dmcg"),
    ("cjd", "cjs"),
    ("cjswd", "cjsws"),
    ("cjswgs", "cjsws"),
    ("cjswgd", "cjswgs"),
    ("pbd", "pbs"),
    ("pbswd", "pbsws"),
    ("pbswgs", "pbsws"),
    ("pbswgd", "pbswgs"),
    ("mjd", "mjs"),
    ("mjswd", "mjsws"),
    ("mjswgs", "mjsws"),
    ("mjswgd", "mjswgs"),
    ("jsd", "jss"),
    ("jswd", "jsws"),
    ("jswgd", "jswgs"),
    ("njd", "njs"),
    ("xtid", "xtis"),
    ("ijthdfwd", "ijthsfwd"),
    ("ijthdrev", "ijthsrev"),
    ("xjbvd", "xjbvs"),
    ("bvd", "bvs"),
    ("jtsd", "jtss"),
    ("jtsswd", "jtssws"),
    ("jtsswgd", "jtsswgs"),
];

/// The same for tunnelling in the junctions, of both names for a drain.
const INHERITED_TUNNELLING: [(&str, &str); 12] = [
    ("njtsd", "njts"),
    ("njtsswd", "njtssw"),
    ("njtsswgd", "njtsswg"),
    ("xtsd", "xtss"),
    ("xtsswd", "xtssws"),
    ("xtsswgd", "xtsswgs"),
    ("tnjtsd", "tnjts"),
    ("tnjtsswd", "tnjtssw"),
    ("tnjtsswgd", "tnjtsswg"),
    ("vtsd", "vtss"),
    ("vtsswd", "vtssws"),
    ("vtsswgd", "vtsswgs"),
];

/// What names of the four dependences on the size start with.
const PREFIXES: [&str; 4] = ["", "l", "w", "p"];

/// Whether `entry` of a table stands for `name`.
fn covers(entry: &str, name: &str) -> bool {
    match entry.strip_prefix('*') {
        Some(base) => name.strip_suffix(base).is_some_and(|start| PREFIXES.contains(&start)),
        None => entry == name,
    }
}

/// The first release with the parameter `name`.
fn since(name: &str) -> Bsim4 {
    let added = ADDED.iter().find(|(_, names)| names.iter().any(|entry| covers(entry, name)));
    added.map_or(Bsim4::V4_5, |(release, _)| *release)
}

/// The card as `release` reads it: with one name for each parameter, without
/// those of later releases, and with what follows from other parameters.
pub(super) fn normalised(card: &ModelCard, release: Bsim4) -> ModelCard {
    let mut params = ParamSet::default();
    for (name, value) in card.params.iter() {
        if since(name) > release {
            continue;
        }
        let name = match name {
            "vtho" => "vth0",
            "lvtho" => "lvth0",
            "wvtho" => "wvth0",
            "pvtho" => "pvth0",
            name => name,
        };
        params.set(name, value.clone());
    }
    for (own, common) in [("aig", "aigsd"), ("big", "bigsd"), ("cig", "cigsd")] {
        take_common(&mut params, own, common);
    }
    for (name, from) in INHERITED.iter().chain(&INHERITED_TUNNELLING) {
        match (name.strip_prefix('*'), from.strip_prefix('*')) {
            (Some(name), Some(from)) => {
                for start in PREFIXES {
                    inherit(&mut params, &format!("{start}{name}"), &format!("{start}{from}"));
                }
            }
            _ => inherit(&mut params, name, from),
        }
    }
    ModelCard { params, ..card.clone() }
}

fn inherit(params: &mut ParamSet, name: &str, from: &str) {
    if params.get(name).is_none()
        && let Some(value) = params.get(from).cloned()
    {
        params.set(name, value);
    }
}

/// Tunnelling into source and drain has one parameter for both. It wins over
/// those for one side, unless only these are given.
fn take_common(params: &mut ParamSet, own: &str, common: &str) {
    let sides = ["s", "d"].map(|side| format!("{own}{side}"));
    let separate = sides.iter().any(|name| params.get(name).is_some());
    if params.get(common).is_none() && separate {
        return;
    }
    for start in PREFIXES {
        let value = params.get(&format!("{start}{common}")).cloned();
        for name in &sides {
            let name = format!("{start}{name}");
            match &value {
                Some(value) => params.set(name, value.clone()),
                None if start.is_empty() => {}
                None => params.set(name, ohmic_device::ParamValue::Number(0.0)),
            }
        }
    }
}

/// Warnings about the parameters that only later releases have.
pub(super) fn too_new(spec: &ElementSpec, card: &ModelCard, release: Bsim4) -> Vec<BuildWarning> {
    let names = card.params.iter().map(|(name, _)| name).filter(|name| since(name) > release);
    names
        .map(|name| BuildWarning {
            instance: spec.name.clone(),
            model: Some(card.name.clone()),
            parameter: name.to_owned(),
            message: format!("`{name}` has no effect: this version of BSIM4 has no such parameter"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ohmic_device::ParamValue;

    use super::*;

    fn card(given: &[(&str, f64)]) -> ModelCard {
        let mut params = ParamSet::default();
        for (name, value) in given {
            params.set(*name, ParamValue::Number(*value));
        }
        ModelCard { name: "n".into(), kind: "nmos".into(), params, bin: None }
    }

    #[test]
    fn a_release_only_sees_its_own_parameters() {
        let given = card(&[("lfgidl", 1.0), ("ados", 2.0), ("ketac", 3.0), ("vtho", 0.4)]);
        let seen = |release| {
            let card = normalised(&given, release);
            ["lfgidl", "ados", "ketac", "vth0"].map(|name| card.params.get(name).is_some())
        };
        assert_eq!(seen(Bsim4::V4_5), [false, false, false, true]);
        assert_eq!(seen(Bsim4::V4_6), [false, true, false, true]);
        assert_eq!(seen(Bsim4::V4_7), [true, true, false, true]);
        assert_eq!(seen(Bsim4::V4_8), [true; 4]);
    }

    #[test]
    fn one_parameter_can_stand_for_others() {
        let card = normalised(
            &card(&[("cjsws", 1.0), ("pagidl", 2.0), ("lkgisl", 3.0), ("lkgidl", 4.0)]),
            Bsim4::V4_8,
        );
        for (name, value) in [("cjswgd", 1.0), ("pagisl", 2.0), ("lkgisl", 3.0)] {
            assert_eq!(card.params.number(name), Some(value), "{name}");
        }
    }

    #[test]
    fn a_common_parameter_wins_over_those_of_one_side() {
        let both = normalised(&card(&[("aigsd", 1.0), ("aigs", 2.0), ("laigs", 3.0)]), Bsim4::V4_8);
        assert_eq!(both.params.number("aigs"), Some(1.0));
        assert_eq!(both.params.number("laigs"), Some(0.0));
        let one = normalised(&card(&[("aigs", 2.0), ("laigs", 3.0), ("laigsd", 4.0)]), Bsim4::V4_8);
        assert_eq!(one.params.number("aigs"), Some(2.0));
        assert_eq!(one.params.number("laigs"), Some(3.0));
        assert_eq!(one.params.number("aigd"), None);
        let none = normalised(&card(&[("laigsd", 4.0)]), Bsim4::V4_8);
        assert_eq!(none.params.number("laigd"), Some(4.0));
    }
}
