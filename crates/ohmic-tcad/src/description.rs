//! A device as its cards describe it.

use crate::Problem;
use crate::card::Card;
use crate::doping::Profile;
use crate::mesh::MeshCards;
use crate::regions::Regions;
use crate::structure::Structure;

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;
/// Square centimetres in a square metre.
const PER_SQUARE_METRE: f64 = 1e4;
/// The iterations that a static solution may take, unless `itlim` says otherwise.
const ITERATIONS: u32 = 20;

/// What a description in one dimension cannot have.
const TWO_DIMENSIONS: &str = "needs two dimensions, which `level=2` has";

/// The physical effects that are switched on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Effects {
    pub(crate) narrowing: bool,
    pub(crate) traps: bool,
    pub(crate) lifetime_by_doping: bool,
    pub(crate) auger: bool,
    pub(crate) avalanche: bool,
    pub(crate) mobility_by_doping: bool,
    pub(crate) mobility_by_field: bool,
    pub(crate) mobility_by_heat: bool,
    /// Of carriers in the layers below interfaces, and its decrease in the field across them.
    pub(crate) mobility_at_surfaces: bool,
    pub(crate) mobility_across_layers: bool,
    /// Whether they start from the mobility elsewhere.
    pub(crate) mobility_matched: bool,
}

/// The devices in one dimension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Two contacts at the ends.
    Diode,
    /// A third one in between.
    Transistor,
}

/// The contact at the base of a transistor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Base {
    pub(crate) node: usize,
    /// Its area relative to that of the device over its distance, in 1/cm.
    pub(crate) reach: f64,
}

/// A device in one dimension.
#[derive(Clone, Debug)]
pub(crate) struct Description {
    /// Positions of the nodes in um.
    pub(crate) nodes: Vec<f64>,
    /// Donors less acceptors and their sum, at each node, in 1/cm3.
    pub(crate) net: Vec<f64>,
    pub(crate) total: Vec<f64>,
    pub(crate) regions: Regions,
    pub(crate) base: Option<Base>,
    pub(crate) effects: Effects,
    /// The area of a device of size 1, in cm2.
    pub(crate) area: f64,
    /// Where the constants were measured, in kelvin.
    pub(crate) nominal: Option<f64>,
    pub(crate) iterations: u32,
}

/// What descriptions in one and in two dimensions share.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Common {
    pub(crate) effects: Effects,
    /// Where the constants were measured, in kelvin.
    pub(crate) nominal: Option<f64>,
    pub(crate) iterations: u32,
}

/// The cards of a description, sorted by what they are about.
pub(crate) struct Sorted {
    cards: Vec<Option<(usize, Card)>>,
    remarks: Vec<Problem>,
}

impl Sorted {
    pub(crate) fn new<'a>(texts: impl Iterator<Item = &'a str>) -> Result<Self, Problem> {
        let mut cards = Vec::new();
        for (index, text) in texts.enumerate() {
            let card =
                Card::parse(text).map_err(|message| Problem { card: Some(index), message })?;
            cards.push(Some((index, card)));
        }
        Ok(Self { cards, remarks: Vec::new() })
    }

    /// Hands every card of a type to `read`, and checks that nothing is left of it.
    /// What `read` returns has no effect.
    pub(crate) fn each(
        &mut self,
        name: &str,
        mut read: impl FnMut(&mut Card) -> Result<Vec<&'static str>, String>,
    ) -> Result<(), Problem> {
        for place in &mut self.cards {
            let Some((index, mut card)) = place.take_if(|(_, card)| card.name() == name) else {
                continue;
            };
            let problem = |message| Problem { card: Some(index), message };
            for idle in read(&mut card).map_err(problem)? {
                let message = format!("`{idle}` of the card `{name}` has no effect");
                self.remarks.push(problem(message));
            }
            card.finish().map_err(problem)?;
        }
        Ok(())
    }

    /// Shows every card of a type to `read`, and leaves it for another reader.
    pub(crate) fn peek(
        &mut self,
        name: &str,
        mut read: impl FnMut(&mut Card) -> Result<(), String>,
    ) -> Result<(), Problem> {
        for (index, card) in self.cards.iter_mut().flatten() {
            if card.name() == name {
                read(card).map_err(|message| Problem { card: Some(*index), message })?;
            }
        }
        Ok(())
    }

    /// Notes something about the whole description that has no effect.
    pub(crate) fn remark(&mut self, message: String) {
        self.remarks.push(Problem { card: None, message });
    }

    /// Reports the first card that nobody read. Those are for two dimensions only.
    pub(crate) fn finish(self) -> Result<Vec<Problem>, Problem> {
        match self.cards.into_iter().flatten().next() {
            Some((index, card)) => Err(Problem {
                card: Some(index),
                message: format!("the card `{}` {TWO_DIMENSIONS}", card.name()),
            }),
            None => Ok(self.remarks),
        }
    }
}

/// What the `options` cards say.
#[derive(Clone, Copy, Debug)]
struct General {
    area: f64,
    nominal: Option<f64>,
    /// Of the contact of the base: its share of the area, and its distance and its place in
    /// um, if given.
    base_area: f64,
    base_length: Option<f64>,
    base_depth: Option<f64>,
}

impl Description {
    /// Reads cards. Returns also what has no effect.
    pub(crate) fn read<'a>(
        shape: Shape,
        texts: impl Iterator<Item = &'a str>,
    ) -> Result<(Self, Vec<Problem>), Problem> {
        let whole = |message: String| Problem { card: None, message };
        let mut cards = Sorted::new(texts)?;
        cards.each("title", |_| Ok(Vec::new()))?;
        let general = read_options(&mut cards, shape)?;
        let mut mesh = MeshCards::default();
        cards.each("x.mesh", |card| mesh.add(card))?;
        let nodes = mesh.finish("x.mesh", 3).map_err(whole)?;
        let regions = Regions::read(&mut cards, &nodes)?;
        regions.check_contacts()?;
        let effects = read_effects(&mut cards, false)?;
        let iterations = read_method(&mut cards, false)?;
        let (net, total) = read_doping(&mut cards, &nodes, &regions)?;
        cards.each("output", |card| Ok(card.without_effect(&OUTPUTS)))?;
        let remarks = cards.finish()?;
        let General { area, nominal, .. } = general;
        let mut description =
            Self { nodes, net, total, regions, base: None, effects, area, nominal, iterations };
        if shape == Shape::Transistor {
            description.base = Some(description.find_base(&general).map_err(whole)?);
        }
        Ok((description, remarks))
    }

    /// The last node of the emitter and that of the base, which the doping tells.
    fn junctions(&self) -> Result<[usize; 2], String> {
        let doped: Vec<usize> = (0..self.net.len()).filter(|node| self.net[*node] != 0.0).collect();
        let changes = doped.windows(2).filter(|pair| self.net[pair[0]] * self.net[pair[1]] < 0.0);
        let changes: Vec<usize> = changes.map(|pair| pair[0]).collect();
        <[usize; 2]>::try_from(changes).map_err(|changes| {
            format!(
                "a bipolar transistor needs two junctions between its ends, but this doping has {}",
                changes.len()
            )
        })
    }

    /// Finds the contact of the base.
    fn find_base(&self, general: &General) -> Result<Base, String> {
        if (0..self.nodes.len()).any(|node| !self.regions.conducts(node))
            || (0..self.nodes.len() - 1).any(|edge| self.regions.is_insulating(edge))
        {
            return Err("a transistor in one dimension cannot have an insulator".to_owned());
        }
        let [emitter, last] = self.junctions()?;
        let node = match general.base_depth {
            Some(depth) => {
                let distance = |node: &usize| (self.nodes[*node] - depth).abs();
                let node = (0..self.nodes.len())
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                    .filter(|node| (emitter + 1..=last).contains(node));
                node.ok_or_else(|| {
                    format!(
                        "`base.depth` = {depth} is not in the base, which reaches from {} to {} um",
                        self.nodes[emitter + 1],
                        self.nodes[last]
                    )
                })?
            }
            None => self.usual_base([emitter, last])?,
        };
        let length = general.base_length.unwrap_or_else(|| self.nodes[node] - self.nodes[node - 1]);
        Ok(Base { node, reach: general.base_area / (length * MICROMETRE) })
    }

    /// The node that ngspice 47 takes: the middle of the base, unless another node of the base
    /// has more majority carriers. Then it is the one before that with the most.
    fn usual_base(&self, [emitter, last]: [usize; 2]) -> Result<usize, String> {
        let nominal = self.nominal.unwrap_or(NOMINAL);
        let device = Structure::new(self, nominal, nominal);
        let points = device.equilibrium().ok_or("found no equilibrium for this doping")?;
        let sign = self.net[last].signum();
        let height = |node: usize| sign * points[node][0];
        let middle = usize::midpoint(emitter, last);
        let highest = (emitter + 1..=last).rev().max_by(|a, b| height(*a).total_cmp(&height(*b)));
        Ok(match highest {
            Some(highest) if height(highest) > height(middle) + PLATEAU => {
                (highest - 1).max(emitter + 1)
            }
            _ => middle.max(emitter + 1),
        })
    }
}

/// Centimetres in a micrometre.
const MICROMETRE: f64 = 1e-4;
/// The usual nominal temperature in kelvin.
const NOMINAL: f64 = 300.15;
/// Potentials that differ less are the same, in volts.
const PLATEAU: f64 = 1e-10;

/// What an `output` card asks for: files and tables that are not written.
pub(crate) const OUTPUTS: [&str; 28] = [
    "all.debug",
    "op.debug",
    "dc.debug",
    "tran.debug",
    "ac.debug",
    "pz.debug",
    "material",
    "statistics",
    "rootfile",
    "psi",
    "equ.psi",
    "vac.psi",
    "doping",
    "n.conc",
    "p.conc",
    "phin",
    "phip",
    "phic",
    "phiv",
    "e.field",
    "jc",
    "jd",
    "jn",
    "jp",
    "jt",
    "unet",
    "mun",
    "mup",
];

fn read_options(cards: &mut Sorted, shape: Shape) -> Result<General, Problem> {
    let mut general = General {
        area: PER_SQUARE_METRE,
        nominal: None,
        base_area: 1.0,
        base_length: None,
        base_depth: None,
    };
    cards.each("options", |card| {
        // They only choose how ngspice limits voltages, which is not needed here.
        match shape {
            Shape::Diode => ["resistor", "capacitor", "diode"].iter(),
            Shape::Transistor => ["bipolar"].iter(),
        }
        .for_each(|name| {
            card.flag(name);
        });
        if let Some(area) = card.positive("defa")? {
            general.area = area * PER_SQUARE_METRE;
        }
        general.nominal = read_nominal(card)?.or(general.nominal);
        // Files with a state are neither read nor written: a device finds its own.
        let mut idle = card.without_effect(&["ic.file", "unique"]);
        if shape == Shape::Diode {
            idle.extend(card.without_effect(&["base.area", "base.length", "base.depth"]));
            return Ok(idle);
        }
        general.base_area = card.positive("base.area")?.unwrap_or(general.base_area);
        general.base_length = card.positive("base.length")?.or(general.base_length);
        general.base_depth = card.number("base.depth").or(general.base_depth);
        Ok(idle)
    })?;
    Ok(general)
}

/// Reads the cards that are the same in two dimensions, apart from the size of the device.
pub(crate) fn read_common(cards: &mut Sorted) -> Result<Common, Problem> {
    cards.each("title", |_| Ok(Vec::new()))?;
    let mut nominal = None;
    cards.each("options", |card| {
        // They only choose how ngspice limits voltages, which is not needed here.
        for name in
            ["resistor", "capacitor", "diode", "bipolar", "moscap", "mosfet", "jfet", "mesfet"]
        {
            card.flag(name);
        }
        nominal = read_nominal(card)?.or(nominal);
        Ok(card.without_effect(&["ic.file", "unique", "base.area", "base.length", "base.depth"]))
    })?;
    let effects = read_effects(cards, true)?;
    let iterations = read_method(cards, true)?;
    cards.each("output", |card| Ok(card.without_effect(&OUTPUTS)))?;
    Ok(Common { effects, nominal, iterations })
}

/// The nominal temperature in kelvin.
fn read_nominal(card: &mut Card) -> Result<Option<f64>, String> {
    match card.number("tnom") {
        Some(celsius) if celsius <= -CELSIUS => {
            Err(format!("`tnom` = {celsius} is below absolute zero"))
        }
        celsius => Ok(celsius.map(|celsius| celsius + CELSIUS)),
    }
}

/// Only a plane has surfaces along which carriers move.
fn read_effects(cards: &mut Sorted, is_plane: bool) -> Result<Effects, Problem> {
    let mut effects = Effects::default();
    cards.each("models", |card| {
        let places = [
            ("bgn", &mut effects.narrowing),
            ("srh", &mut effects.traps),
            ("conctau", &mut effects.lifetime_by_doping),
            ("auger", &mut effects.auger),
            ("avalanche", &mut effects.avalanche),
            ("concmob", &mut effects.mobility_by_doping),
            ("fieldmob", &mut effects.mobility_by_field),
            ("tempmob", &mut effects.mobility_by_heat),
        ];
        for (name, place) in places {
            *place = card.flag(name).unwrap_or(*place);
        }
        let of_surfaces = ["surfmob", "transmob", "matchmob"];
        if let Some(name) =
            of_surfaces.iter().find(|name| !is_plane && card.flag(name) == Some(true))
        {
            return Err(format!("`{name}` of the card `models` {TWO_DIMENSIONS}"));
        }
        if is_plane {
            let places = [
                ("surfmob", &mut effects.mobility_at_surfaces),
                ("transmob", &mut effects.mobility_across_layers),
                ("matchmob", &mut effects.mobility_matched),
            ];
            for (name, place) in places {
                *place = card.flag(name).unwrap_or(*place);
            }
        }
        Ok(Vec::new())
    })?;
    let of_surfaces =
        [("transmob", effects.mobility_across_layers), ("matchmob", effects.mobility_matched)];
    for (name, is_on) in of_surfaces {
        if is_on && !effects.mobility_at_surfaces {
            cards.remark(format!("`{name}` has no effect without `surfmob`"));
        }
    }
    if effects.lifetime_by_doping && !effects.traps {
        cards.remark("`conctau` has no effect without `srh`".to_owned());
    }
    Ok(effects)
}

/// The largest number of iterations. In a plane, `onecarrier` is only a remark.
fn read_method(cards: &mut Sorted, is_plane: bool) -> Result<u32, Problem> {
    let mut iterations = ITERATIONS;
    cards.each("method", |card| {
        let mut idle = card.without_effect(&["devtol", "frequency"]);
        if is_plane {
            idle.extend(card.without_effect(&["nomobderiv"]));
            // Turned off, it asks for what is done anyway.
            if card.flag("onecarrier") == Some(true) {
                idle.push("onecarrier");
            }
        }
        match card.word("ac.analysis").as_deref() {
            None | Some("direct") => {}
            Some("sor") => idle.push("ac.analysis"),
            Some(other) => {
                return Err(format!("`ac.analysis` can be `direct` or `sor`, not `{other}`"));
            }
        }
        // A smaller limit is meant to give up sooner, which gains nothing here.
        iterations = card.count("itlim")?.map_or(iterations, |limit| limit.max(ITERATIONS));
        Ok(idle)
    })?;
    Ok(iterations)
}

/// The net and the total doping at each node.
fn read_doping(
    cards: &mut Sorted,
    nodes: &[f64],
    regions: &Regions,
) -> Result<(Vec<f64>, Vec<f64>), Problem> {
    let ends = [nodes[0], nodes[nodes.len() - 1]];
    let (mut net, mut total) = (vec![0.0; nodes.len()], vec![0.0; nodes.len()]);
    cards.each("doping", |card| {
        let (profile, idle) = Profile::read(card)?;
        let is_meant = regions.are_among(profile.domains.as_deref())?;
        for (at, &x) in nodes.iter().enumerate() {
            if is_meant[at] && regions.conducts(at) {
                let concentration = profile.at(x, ends);
                net[at] += concentration;
                total[at] += concentration.abs();
            }
        }
        Ok(idle)
    })?;
    Ok((net, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: [&str; 6] = [
        "options defa=1e-12",
        "x.mesh loc=0 n=1",
        "x.mesh loc=1 n=11",
        "domain num=1 material=2",
        "material num=2 silicon",
        "doping unif n.type conc=1e16",
    ];

    fn with(more: &[&'static str]) -> Result<(Description, Vec<Problem>), Problem> {
        Description::read(Shape::Diode, CARDS.iter().chain(more).copied())
    }

    #[test]
    fn cards_may_come_in_any_order() {
        let (device, remarks) = Description::read(
            Shape::Diode,
            CARDS
                .iter()
                .rev()
                .copied()
                .filter(|card| {
                    // Only the lines of the mesh have an order.
                    !card.starts_with("x.mesh")
                })
                .chain(CARDS[1..3].iter().copied()),
        )
        .unwrap();
        assert_eq!(remarks, []);
        assert_eq!((device.nodes.len(), device.net[3]), (11, 1e16));
        assert!((device.area - 1e-8).abs() < 1e-20);
    }

    #[test]
    fn doping_is_added_up_in_its_domains() {
        let (device, _) =
            with(&["domain num=7 material=2 x.l=0.45", "doping unif p.type conc=3e16 domains=7"])
                .unwrap();
        assert_eq!([device.net[4], device.net[5]], [1e16, -2e16]);
        assert_eq!([device.total[4], device.total[5]], [1e16, 4e16]);
    }

    #[test]
    fn what_is_missing_is_named_with_its_card() {
        let problem = |card: &'static str| with(&[card]).unwrap_err();
        for (card, part) in [
            ("models surfmob", "`surfmob` of the card `models`"),
            ("material num=3 salt", "no parameter of `material` `salt`"),
            ("method onec", "`onecarrier`"),
            ("options bipolar", "`bipolar`"),
            ("electrode num=1", "the card `electrode`"),
            ("y.mesh loc=0 n=1", "the card `y.mesh` needs two dimensions, which `level=2` has"),
            ("doping suprem3 n.type conc=1", "needs a shape"),
            ("doping gauss conc=1 y.l=0", "`y.low`"),
            ("domain num=2 material=2 x.l=1 x.h=0", "above `x.high`"),
            ("material num=2 gaas", "two `material` cards"),
            ("doping unif p.type conc=1 domains=1,9", "has the number 9"),
        ] {
            let problem = problem(card);
            assert_eq!(problem.card, Some(6), "{card}");
            assert!(problem.message.contains(part), "{card}: {}", problem.message);
        }
    }

    #[test]
    fn what_has_no_effect_is_a_remark() {
        let (_, remarks) =
            with(&["output stat psi ^doping", "method ac=direct devtol=1e-9"]).unwrap();
        let messages: Vec<&str> = remarks.iter().map(|remark| &*remark.message).collect();
        assert_eq!(messages.len(), 4);
        assert!(messages[0].contains("`devtol` of the card `method`"));
        assert_eq!(remarks[0].card, Some(7));
        assert!(messages[1].contains("`statistics` of the card `output`"));
        assert_eq!(remarks[3].card, Some(6));
        let (_, remarks) = with(&["models conctau auger"]).unwrap();
        assert_eq!(remarks[0].message, "`conctau` has no effect without `srh`");
    }
}
