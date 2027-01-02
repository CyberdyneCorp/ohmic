//! Finds the ratings on models and elements for `.option warn=1` and `.ratings`.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{
    Area, Derating, ElementKind, ElementSpec, Flow, Leads, ModelCard, ParamSet, Rated, Rating,
    Warmth,
};

use crate::CELSIUS;

/// How often a rating is reported in one analysis, as in ngspice.
pub(crate) const USUAL_COUNT: usize = 5;

/// The names of a voltage and the terminals that it is between.
type Voltage = (&'static [&'static str], [usize; 2]);

const TWO_ENDS: [Voltage; 1] = [(&["bv_max"], [0, 1])];
/// Collector, base, emitter and substrate. The names without an underscore are those of VBIC.
const BIPOLAR: [Voltage; 4] = [
    (&["vbe_max", "bvbe"], [1, 2]),
    (&["vbc_max", "bvbc"], [1, 0]),
    (&["vce_max", "bvce"], [0, 2]),
    (&["vcs_max", "bvsub"], [0, 3]),
];
/// Drain, gate, source and bulk.
const MOS: [Voltage; 6] = [
    (&["vgs_max"], [1, 2]),
    (&["vgd_max"], [1, 0]),
    (&["vgb_max"], [1, 3]),
    (&["vds_max"], [0, 2]),
    (&["vbs_max"], [3, 2]),
    (&["vbd_max"], [3, 0]),
];
/// Drain, gate and source. The gate can have other limits in the reverse direction.
const POWER_MOS: [Voltage; 3] =
    [(&["vgs_max"], [1, 2]), (&["vgd_max"], [1, 0]), (&["vds_max"], [0, 2])];
const REVERSE: [(&str, &str); 2] = [("vgs_max", "vgsr_max"), ("vgd_max", "vgdr_max")];

/// Currents, by the parameter.
type Current = (&'static str, Flow);

const fn only(name: &'static str) -> Flow {
    Flow { name, reverse: None }
}

/// That of the drain, where the result `id` is the channel alone.
const POWER_DRAIN: Flow = Flow { name: "id", reverse: Some("idio") };
/// The same from the source to the drain.
const POWER_SOURCE: Flow = Flow { name: "idio", reverse: Some("id") };

const DIODE_CURRENT: [Current; 1] = [("id_max", only("id"))];
const BIPOLAR_CURRENTS: [Current; 2] = [("ic_max", only("ic")), ("ib_max", only("ib"))];
const DRAIN_CURRENT: [Current; 1] = [("id_max", POWER_DRAIN)];

/// What can be rated on a type of device: voltages, currents, and whether there is power.
fn rated(card: &ModelCard) -> Option<(&'static [Voltage], &'static [Current], bool)> {
    // HICUM does not tell its currents.
    let is_hicum = card.params.number("level") == Some(8.0);
    Some(match card.kind.as_str() {
        "r" | "c" => (&TWO_ENDS, &[], false),
        "d" => (&TWO_ENDS, &DIODE_CURRENT, true),
        "npn" | "pnp" if is_hicum => (&BIPOLAR, &[], false),
        "npn" | "pnp" => (&BIPOLAR, &BIPOLAR_CURRENTS, true),
        "nmos" | "pmos" => (&MOS, &[], false),
        "vdmosn" | "vdmosp" => (&POWER_MOS, &DRAIN_CURRENT, true),
        _ => return None,
    })
}

/// Where the curves of `.soa` apply on a type of device: the terminals of the voltage, the current,
/// and whether the voltage counts in one direction only.
fn area_of(card: &ModelCard) -> Option<([usize; 2], Flow, bool)> {
    Some(match card.kind.as_str() {
        "d" => ([0, 1], only("id"), true),
        "npn" | "pnp" => ([0, 2], only("ic"), false),
        "nmos" | "pmos" => ([0, 2], only("id"), false),
        "vdmosn" | "vdmosp" => ([0, 2], POWER_DRAIN, false),
        _ => return None,
    })
}

/// Whether a model can have a `.soa`.
pub(crate) fn has_area(card: &ModelCard) -> bool {
    area_of(card).is_some()
}

/// Finds the ratings of one device and the names of the parameters they come from.
struct Finder<'a> {
    spec: &'a ElementSpec,
    params: &'a ParamSet,
    model: Option<Arc<str>>,
    limits: Vec<Rating>,
    used: Vec<&'static str>,
}

impl Finder<'_> {
    fn limit(&mut self, name: &'static str) -> Option<f64> {
        let limit = self.params.number(name)?;
        self.used.push(name);
        Some(limit)
    }

    fn add(&mut self, parameter: &str, quantity: Rated, limit: f64) {
        self.limits.push(Rating {
            device: self.spec.name.clone(),
            model: self.model.clone(),
            parameter: parameter.to_owned(),
            quantity,
            limit,
        });
    }

    fn voltages(&mut self, voltages: &[Voltage], signed: &[(&str, &'static str)]) {
        // An element without the last terminal has it at ground.
        let node = |at: usize| self.spec.terminals.get(at).copied().unwrap_or(Unknown::GROUND);
        let sign = match &self.spec.model {
            Some(card) if card.kind == "vdmosp" => [1, 0],
            _ => [0, 1],
        };
        let found: Vec<_> = voltages.iter().map(|(names, ends)| (*names, ends.map(node))).collect();
        for (names, ends) in found {
            let forward = sign.map(|at: usize| ends[at]);
            let reverse = signed.iter().find(|(name, _)| names.contains(name));
            let reverse = reverse.and_then(|(_, name)| Some((*name, self.limit(name)?)));
            for name in names {
                let Some(limit) = self.limit(name) else { continue };
                let quantity =
                    if reverse.is_some() { Rated::Forward(forward) } else { Rated::Voltage(ends) };
                self.add(name, quantity, limit);
            }
            if let Some((name, limit)) = reverse {
                self.add(name, Rated::Forward([forward[1], forward[0]]), limit);
            }
        }
    }

    /// The loss of power above the nominal temperature, if the model tells it.
    fn derating(&mut self) -> Option<Derating> {
        let resistance = self.params.number("rth0").filter(|resistance| *resistance > 0.0)?;
        let nominal = self.params.number("tnom")? + CELSIUS;
        let warmth = self.warmth();
        // A diode that heats itself needs the resistance for that, too.
        if warmth.node.is_ground() {
            self.used.push("rth0");
        }
        Some(Derating { resistance, nominal, warmth })
    }

    fn warmth(&self) -> Warmth {
        let own = |name| self.spec.params.number(name);
        let node = match self.spec.terminals[..] {
            [_, _, node] if matches!(self.spec.kind, ElementKind::Diode) => node,
            _ => Unknown::GROUND,
        };
        let temperature = own("temp").map(|celsius| celsius + CELSIUS);
        Warmth { own: temperature, rise: own("dtemp").unwrap_or(0.0), node }
    }

    /// The resistances whose power a device does not count as its own. In a power MOSFET that
    /// conducts they have most of it.
    fn leads(&self, card: &ModelCard) -> Option<Leads> {
        let ends = |at: [usize; 2]| at.map(|at| self.spec.terminals[at]);
        match (card.kind.as_str(), self.spec.terminals.len()) {
            // With a node for its warmth, a diode counts them itself.
            ("d", 2) => Some(Leads { ends: ends([0, 1]), current: only("id") }),
            ("vdmosn" | "vdmosp", 3..) => Some(Leads { ends: ends([0, 2]), current: POWER_DRAIN }),
            _ => None,
        }
    }

    /// The curves of `.soa`.
    fn area(&mut self, card: &ModelCard, areas: &HashMap<String, Arc<Area>>) {
        let found = areas.get(&card.name).zip(area_of(card));
        let Some((area, (ends, current, is_forward))) = found else { return };
        let node = |at: usize| self.spec.terminals.get(at).copied().unwrap_or(Unknown::GROUND);
        let (ends, area) = (ends.map(node), Arc::clone(area));
        let copies = self.spec.params.number("m").unwrap_or(1.0);
        self.add("soa", Rated::Area { ends, current, copies, is_forward, area }, 1.0);
    }

    /// The warmth of a device with a node for it.
    fn heated(&self) -> Option<Warmth> {
        match (&self.spec.kind, &self.spec.terminals[..]) {
            // The voltage of this node is the temperature itself.
            (ElementKind::Mosfet, &[_, _, _, node, _])
                if self.spec.model.as_ref().is_some_and(|card| card.kind.starts_with("vdmos")) =>
            {
                Some(Warmth { own: Some(CELSIUS), rise: 0.0, node })
            }
            _ => Some(self.warmth()).filter(|warmth| !warmth.node.is_ground()),
        }
    }

    fn model(&mut self, card: &ModelCard) {
        let Some((voltages, currents, has_power)) = rated(card) else { return };
        let is_power_mos = card.kind.starts_with("vdmos");
        self.voltages(voltages, if is_power_mos { &REVERSE } else { &[] });
        let copies = self.spec.params.number("m").unwrap_or(1.0);
        // With a limit for the reverse direction, the other one is for the forward direction.
        let reverse = if is_power_mos { self.limit("idr_max") } else { None };
        for (name, flow) in currents {
            if let Some(limit) = self.limit(name) {
                let quantity = match reverse {
                    Some(_) => Rated::OneWay(*flow, copies),
                    None => Rated::Current(*flow, copies),
                };
                self.add(name, quantity, limit);
            }
        }
        if let Some(limit) = reverse {
            self.add("idr_max", Rated::OneWay(POWER_SOURCE, copies), limit);
        }
        if card.kind == "d"
            && let Some(limit) = self.limit("fv_max")
            && let [anode, cathode, ..] = self.spec.terminals[..]
        {
            self.add("fv_max", Rated::Forward([anode, cathode]), limit);
        }
        if let Some(warmth) = self.heated()
            && let Some(limit) = self.limit("te_max")
        {
            self.add("te_max", Rated::Temperature(warmth), limit);
        }
        if has_power && let Some(limit) = self.limit("pd_max") {
            let derating = self.derating();
            let quantity = Rated::Power { copies, derating, leads: self.leads(card) };
            self.add("pd_max", quantity, limit);
        }
    }
}

/// Moves the ratings out of the elements and their models, whose laws do not know them.
pub(crate) fn take(specs: &mut [ElementSpec], areas: &HashMap<String, Arc<Area>>) -> Vec<Rating> {
    let mut limits = Vec::new();
    // Elements share cards, and still do so afterwards.
    let mut cards: HashMap<*const ModelCard, Arc<ModelCard>> = HashMap::new();
    for spec in specs {
        if let Some(card) = spec.model.clone() {
            let model = Some(Arc::from(card.name.as_str()));
            let mut finder =
                Finder { spec, params: &card.params, model, limits: Vec::new(), used: Vec::new() };
            finder.model(&card);
            finder.area(&card, areas);
            let Finder { limits: found, used, .. } = finder;
            limits.extend(found);
            if !used.is_empty() {
                let rest = cards.entry(Arc::as_ptr(&card)).or_insert_with(|| {
                    let mut rest = ModelCard::clone(&card);
                    used.iter().for_each(|name| rest.params.remove(name));
                    Arc::new(rest)
                });
                spec.model = Some(Arc::clone(rest));
            }
        }
        if matches!(spec.kind, ElementKind::Resistor { .. } | ElementKind::Capacitor { .. }) {
            // The limit of the element counts instead of that of the model.
            let (params, model) = (&spec.params, None);
            let mut finder = Finder { spec, params, model, limits: Vec::new(), used: Vec::new() };
            finder.voltages(&TWO_ENDS, &[]);
            if !finder.limits.is_empty() {
                while limits.pop_if(|known: &mut Rating| known.device == spec.name).is_some() {}
                limits.append(&mut finder.limits);
                spec.params.remove("bv_max");
            }
        }
    }
    limits
}
