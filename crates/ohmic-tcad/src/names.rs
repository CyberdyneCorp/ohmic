//! The names of all cards and of their parameters, and how they are abbreviated.

/// What follows the name of a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Nothing.
    Flag,
    /// One number.
    Number,
    /// One word or a text in quotes.
    Word,
    /// Numbers.
    List,
}

/// A name, what it stands for, and what follows it.
type Name = (&'static str, &'static str, Shape);

/// One type of card.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Kind {
    /// Its names. The first is the usual one.
    pub(crate) names: &'static [&'static str],
    /// Its parameters.
    pub(crate) params: &'static [Name],
}

use Shape::{Flag, List, Number, Word};

/// The cards, comments and `end` left out.
pub(crate) const CARDS: [Kind; 14] = [
    Kind { names: &["boundary", "interface"], params: &BOUNDARY },
    Kind { names: &["contact"], params: &CONTACT },
    Kind { names: &["domain", "region"], params: &DOMAIN },
    Kind { names: &["doping"], params: &DOPING },
    Kind { names: &["electrode"], params: &BOX },
    Kind { names: &["material"], params: &MATERIAL },
    Kind { names: &["method"], params: &METHOD },
    Kind { names: &["mobility"], params: &MOBILITY },
    Kind { names: &["models"], params: &MODELS },
    Kind { names: &["options"], params: &OPTIONS },
    Kind { names: &["output"], params: &OUTPUT },
    Kind { names: &["title"], params: &[] },
    Kind { names: &["x.mesh"], params: &MESH },
    Kind { names: &["y.mesh"], params: &MESH },
];

const BOX: [Name; 9] = [
    ("number", "number", Number),
    ("x.low", "x.low", Number),
    ("x.high", "x.high", Number),
    ("y.low", "y.low", Number),
    ("y.high", "y.high", Number),
    ("ix.low", "ix.low", Number),
    ("ix.high", "ix.high", Number),
    ("iy.low", "iy.low", Number),
    ("iy.high", "iy.high", Number),
];

const BOUNDARY: [Name; 14] = [
    ("domain", "domain", Number),
    ("neighbor", "neighbor", Number),
    ("x.low", "x.low", Number),
    ("x.high", "x.high", Number),
    ("y.low", "y.low", Number),
    ("y.high", "y.high", Number),
    ("ix.low", "ix.low", Number),
    ("ix.high", "ix.high", Number),
    ("iy.low", "iy.low", Number),
    ("iy.high", "iy.high", Number),
    ("qf", "qf", Number),
    ("sn", "sn", Number),
    ("sp", "sp", Number),
    ("layer.width", "layer.width", Number),
];

const CONTACT: [Name; 2] = [("number", "number", Number), ("workfunction", "workfunction", Number)];

const DOMAIN: [Name; 10] = [
    ("number", "number", Number),
    ("material", "material", Number),
    ("x.low", "x.low", Number),
    ("x.high", "x.high", Number),
    ("y.low", "y.low", Number),
    ("y.high", "y.high", Number),
    ("ix.low", "ix.low", Number),
    ("ix.high", "ix.high", Number),
    ("iy.low", "iy.low", Number),
    ("iy.high", "iy.high", Number),
];

/// The parameter with the numbers of the file that `infile` names.
pub(crate) const FILE_NUMBERS: &str = "file.numbers";

const DOPING: [Name; 36] = [
    ("domains", "domains", List),
    ("uniform", "uniform", Flag),
    ("linear", "linear", Flag),
    ("gaussian", "gaussian", Flag),
    ("erfc", "erfc", Flag),
    ("exponential", "exponential", Flag),
    ("suprem3", "suprem3", Flag),
    ("ascii", "ascii", Flag),
    ("infile", "infile", Word),
    // Not of CIDER: the numbers of the file, which whoever reads files puts here.
    (FILE_NUMBERS, FILE_NUMBERS, List),
    ("lat.rotate", "lat.rotate", Flag),
    ("lat.unif", "lat.unif", Flag),
    ("lat.lin", "lat.lin", Flag),
    ("lat.gauss", "lat.gauss", Flag),
    ("lat.erfc", "lat.erfc", Flag),
    ("lat.exp", "lat.exp", Flag),
    ("x.axis", "x.axis", Flag),
    ("y.axis", "y.axis", Flag),
    ("n.type", "n.type", Flag),
    ("p.type", "p.type", Flag),
    ("donor", "n.type", Flag),
    ("acceptor", "p.type", Flag),
    ("phosphorus", "n.type", Flag),
    ("arsenic", "n.type", Flag),
    ("antimony", "n.type", Flag),
    ("boron", "p.type", Flag),
    ("x.low", "x.low", Number),
    ("x.high", "x.high", Number),
    ("y.low", "y.low", Number),
    ("y.high", "y.high", Number),
    ("concentration", "concentration", Number),
    ("peak.concentration", "concentration", Number),
    ("location", "location", Number),
    ("range", "location", Number),
    ("char.length", "char.length", Number),
    ("ratio.lat", "ratio.lat", Number),
];

const MATERIAL: [Name; 29] = [
    ("number", "number", Number),
    ("semiconductor", "silicon", Flag),
    ("silicon", "silicon", Flag),
    ("polysilicon", "polysilicon", Flag),
    ("gaas", "gaas", Flag),
    ("insulator", "insulator", Flag),
    ("oxide", "oxide", Flag),
    ("nitride", "nitride", Flag),
    ("affinity", "affinity", Number),
    ("permittivity", "permittivity", Number),
    ("nc", "nc", Number),
    ("nv", "nv", Number),
    ("eg", "eg", Number),
    ("deg.dt", "deg.dt", Number),
    ("eg.tref", "eg.tref", Number),
    ("deg.dn", "deg.dn", Number),
    ("eg.nref", "eg.nref", Number),
    ("nbgnn", "eg.nref", Number),
    ("deg.dp", "deg.dp", Number),
    ("eg.pref", "eg.pref", Number),
    ("nbgnp", "eg.pref", Number),
    ("tn", "tn", Number),
    ("srh.nref", "srh.nref", Number),
    ("tp", "tp", Number),
    ("srh.pref", "srh.pref", Number),
    ("cn", "cn", Number),
    ("cp", "cp", Number),
    ("arichn", "arichn", Number),
    ("arichp", "arichp", Number),
];

const METHOD: [Name; 6] = [
    ("onecarrier", "onecarrier", Flag),
    ("ac.analysis", "ac.analysis", Word),
    ("nomobderiv", "nomobderiv", Flag),
    ("frequency", "frequency", Number),
    ("itlim", "itlim", Number),
    ("devtol", "devtol", Number),
];

const MOBILITY: [Name; 17] = [
    ("material", "material", Number),
    ("electron", "electron", Flag),
    ("hole", "hole", Flag),
    ("majority", "majority", Flag),
    ("minority", "minority", Flag),
    ("mus", "mus", Number),
    ("ec.a", "ec.a", Number),
    ("ec.b", "ec.b", Number),
    ("mumax", "mumax", Number),
    ("mumin", "mumin", Number),
    ("ntref", "ntref", Number),
    ("ntexp", "ntexp", Number),
    ("vsat", "vsat", Number),
    ("vwarm", "vwarm", Number),
    ("concmodel", "concmodel", Word),
    ("fieldmodel", "fieldmodel", Word),
    ("initialize", "initialize", Flag),
];

const MODELS: [Name; 12] = [
    ("bgn", "bgn", Flag),
    ("bgnw", "bgn", Flag),
    ("srh", "srh", Flag),
    ("conctau", "conctau", Flag),
    ("auger", "auger", Flag),
    ("avalanche", "avalanche", Flag),
    ("tempmob", "tempmob", Flag),
    ("concmob", "concmob", Flag),
    ("fieldmob", "fieldmob", Flag),
    ("transmob", "transmob", Flag),
    ("surfmob", "surfmob", Flag),
    ("matchmob", "matchmob", Flag),
];

const OPTIONS: [Name; 18] = [
    ("resistor", "resistor", Flag),
    ("capacitor", "capacitor", Flag),
    ("diode", "diode", Flag),
    ("bipolar", "bipolar", Flag),
    ("bjt", "bipolar", Flag),
    ("moscap", "moscap", Flag),
    ("mosfet", "mosfet", Flag),
    ("jfet", "jfet", Flag),
    ("mesfet", "mesfet", Flag),
    ("ic.file", "ic.file", Word),
    ("unique", "unique", Flag),
    ("defa", "defa", Number),
    ("defw", "defw", Number),
    ("defl", "defl", Number),
    ("base.area", "base.area", Number),
    ("base.length", "base.length", Number),
    ("base.depth", "base.depth", Number),
    ("tnom", "tnom", Number),
];

const OUTPUT: [Name; 29] = [
    ("all.debug", "all.debug", Flag),
    ("op.debug", "op.debug", Flag),
    ("dc.debug", "dc.debug", Flag),
    ("tran.debug", "tran.debug", Flag),
    ("ac.debug", "ac.debug", Flag),
    ("pz.debug", "pz.debug", Flag),
    ("material", "material", Flag),
    ("statistics", "statistics", Flag),
    ("resources", "statistics", Flag),
    ("rootfile", "rootfile", Word),
    ("psi", "psi", Flag),
    ("equ.psi", "equ.psi", Flag),
    ("vac.psi", "vac.psi", Flag),
    ("doping", "doping", Flag),
    ("n.conc", "n.conc", Flag),
    ("p.conc", "p.conc", Flag),
    ("phin", "phin", Flag),
    ("phip", "phip", Flag),
    ("phic", "phic", Flag),
    ("phiv", "phiv", Flag),
    ("e.field", "e.field", Flag),
    ("jc", "jc", Flag),
    ("jd", "jd", Flag),
    ("jn", "jn", Flag),
    ("jp", "jp", Flag),
    ("jt", "jt", Flag),
    ("unet", "unet", Flag),
    ("mun", "mun", Flag),
    ("mup", "mup", Flag),
];

const MESH: [Name; 13] = [
    ("location", "location", Number),
    ("width", "width", Number),
    ("number", "number", Number),
    ("node", "number", Number),
    ("ratio", "ratio", Number),
    ("h.start", "h.start", Number),
    ("h1", "h.start", Number),
    ("h.end", "h.end", Number),
    ("h2", "h.end", Number),
    ("h.max", "h.max", Number),
    ("h3", "h.max", Number),
    // Both may be shortened to one letter, although `n` starts two names.
    ("l", "location", Number),
    ("n", "number", Number),
];

/// Why a word names nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unclear {
    /// No name starts like this.
    Unknown,
    /// Several do.
    Ambiguous(Vec<&'static str>),
}

/// The one of `names` that `word` abbreviates; each comes with what it stands for.
fn abbreviated<T: Copy + PartialEq>(
    word: &str,
    names: impl Iterator<Item = (&'static str, T)> + Clone,
) -> Result<T, Unclear> {
    if let Some((_, exact)) = names.clone().find(|(name, _)| *name == word) {
        return Ok(exact);
    }
    let mut found = names.filter(|(name, _)| !word.is_empty() && name.starts_with(word));
    let Some((first, meaning)) = found.next() else { return Err(Unclear::Unknown) };
    let others: Vec<_> =
        found.filter(|(_, other)| *other != meaning).map(|(name, _)| name).collect();
    if others.is_empty() {
        return Ok(meaning);
    }
    Err(Unclear::Ambiguous(std::iter::once(first).chain(others).collect()))
}

/// The position in [`CARDS`] of the type that `word` names.
pub(crate) fn card(word: &str) -> Result<usize, Unclear> {
    let names = CARDS
        .iter()
        .enumerate()
        .flat_map(|(index, kind)| kind.names.iter().map(move |name| (*name, index)));
    abbreviated(word, names)
}

impl Kind {
    /// The usual name of the parameter that `word` names, and what follows it.
    pub(crate) fn param(&self, word: &str) -> Result<(&'static str, Shape), Unclear> {
        let names = self.params.iter().map(|&(name, usual, shape)| (name, (usual, shape)));
        abbreviated(word, names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(kind: &str, word: &str) -> Result<&'static str, Unclear> {
        CARDS[card(kind).unwrap()].param(word).map(|(name, _)| name)
    }

    #[test]
    fn names_may_be_shortened_as_far_as_they_are_unique() {
        assert_eq!(CARDS[card("dop").unwrap()].names, ["doping"]);
        assert_eq!(card("region"), card("domain"));
        assert!(matches!(card("mo"), Err(Unclear::Ambiguous(names)) if names.len() == 2));
        assert_eq!(card("nonsense"), Err(Unclear::Unknown));
        assert_eq!(param("x.mesh", "n"), Ok("number"));
        assert_eq!(param("x.mesh", "h.m"), Ok("h.max"));
        assert_eq!(param("doping", "gauss"), Ok("gaussian"));
        assert_eq!(param("doping", "x.l"), Ok("x.low"));
        assert_eq!(param("doping", "char.l"), Ok("char.length"));
        assert_eq!(param("models", "aval"), Ok("avalanche"));
        assert!(matches!(param("models", "conc"), Err(Unclear::Ambiguous(_))));
    }
}
