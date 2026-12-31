//! Models in bins: cards `name.1`, `name.2` and so on, each for a range of
//! channel sizes, which an `M` element names together as `name`.
//!
//! The rules are those that ngspice 47 shows. Only BSIM cards with all of
//! `lmin`, `lmax`, `wmin` and `wmax` are bins. A model of the plain name goes
//! first, and hides the bins. The innermost circuit that has either decides.
//! Where bins overlap or touch, the last one written is taken.

use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_device::{ModelCard, SizeBin};
use ohmic_syntax::{Value, Word};

use crate::code;
use crate::elaborate::Elaborator;
use crate::element::Parts;
use crate::model::assigned;
use crate::scope::{ScopeId, Scopes};

/// The name that the elements use for a card that is numbered like a bin.
pub(crate) fn family(name: &str) -> Option<&str> {
    let (family, number) = name.rsplit_once('.')?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    (is_number && !family.is_empty()).then_some(family)
}

impl Elaborator {
    /// The card that an `M` element names, or the bin that its size is in.
    /// `None` means that the reason was reported.
    pub(crate) fn transistor_model(
        &mut self,
        parts: &Parts<'_>,
        word: &Word,
        kinds: &[&str],
    ) -> Option<Arc<ModelCard>> {
        let name = word.text.as_str();
        let home = self.scopes.enclosing(parts.scope).find(|id| {
            let scope = &self.scopes[*id];
            scope.models.contains_key(name) || scope.bins.contains_key(name)
        });
        let plain = home.is_none_or(|id| self.scopes[id].models.contains_key(name));
        let Some(home) = home.filter(|_| !plain) else {
            return self.scopes.model(parts.scope, word, kinds);
        };
        let bins = self.scopes.bins(home, name);
        if bins.is_empty() {
            let message = format!(
                "the model `{name}` is not defined; `{name}.1` and the like stand for it only as \
                 BSIM3, BSIM4, BSIMSOI or HiSIM cards with `lmin`, `lmax`, `wmin` and `wmax`"
            );
            self.scopes.error(code::UNKNOWN_MODEL, message, word.span);
            return None;
        }
        let [length, width] = self.channel_size(parts, name)?;
        let Some((bin, _)) = bins.iter().rev().find(|(_, bin)| bin.holds(length, width)) else {
            let message = no_bin(name, [length, width], &bins);
            self.scopes.error(code::NO_BIN, message, word.span);
            return None;
        };
        let card = self.scopes.binned_card(home, bin)?;
        self.scopes.has_kind(&card, word, kinds).then_some(card)
    }

    /// The length and width by which the bin is chosen. The width is that of all
    /// fingers unless `wnflag` is set, as it is by default in HSPICE.
    fn channel_size(&mut self, parts: &Parts<'_>, model: &str) -> Option<[f64; 2]> {
        let mut read = |name: &str| match parts
            .args
            .assigned
            .iter()
            .find(|(key, _)| key.arguments.is_empty() && key.name.text == name)
        {
            Some((_, [value])) => self.scopes.number(parts.scope, value).map(Some),
            _ => Some(None),
        };
        let (length, width) = (read("l")?, read("w")?);
        let (fingers, by_finger) = (read("nf")?.unwrap_or(1.0), read("wnflag")?);
        let (Some(length), Some(width)) = (length, width) else {
            let message =
                format!("the model `{model}` has bins, so this element needs `l` and `w`");
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        };
        let by_finger = by_finger
            .map(|flag| flag != 0.0)
            .or(self.bins_by_finger)
            .unwrap_or(matches!(self.scopes.dialect, Dialect::Hspice | Dialect::NgspiceHs));
        let width = if by_finger { width / fingers } else { width };
        Some([length * self.scale, width * self.scale])
    }
}

impl Scopes {
    /// The bins of the model `family` that `scope` itself defines, in the order written.
    fn bins(&mut self, scope: ScopeId, family: &str) -> Vec<(String, SizeBin)> {
        let names = self[scope].bins.get(family).cloned().unwrap_or_default();
        let sized = names.into_iter().map(|name| {
            let bin = self.bin(scope, &name)?;
            Some((name, bin))
        });
        sized.flatten().collect()
    }

    /// The sizes that a card is for, unless it is not a bin.
    fn bin(&mut self, scope: ScopeId, name: &str) -> Option<SizeBin> {
        let model = self[scope].models.get(name)?;
        if let Some(bin) = &model.bin {
            return bin.as_deref().copied();
        }
        let command = Arc::clone(&model.command);
        if let Some((_, bin)) = self.literal_bins.get(&Arc::as_ptr(&command)) {
            return Some(*bin);
        }
        let full = format!("{}{name}", self[scope].path);
        let mut read = |parameter: &str| {
            let change = self
                .changes
                .models
                .iter()
                .find(|(model, changed, _)| *model == full && changed == parameter);
            if let Some((.., value)) = change {
                return Some(*value);
            }
            let [value] = assigned(&command.args, parameter)? else { return None };
            self.number(scope, value)
        };
        let has_bins = read("level").is_some_and(|level| {
            ohmic_bsim::is_binned_level(level) || ohmic_hisim::is_binned_level(level)
        });
        let mut range = |least, greatest| Some([read(least)?, read(greatest)?]);
        let bin = has_bins
            .then(|| {
                Some(SizeBin { length: range("lmin", "lmax")?, width: range("wmin", "wmax")? })
            })
            .flatten();
        // Every instance of a subcircuit has the same limits when they are plain
        // numbers, as those of foundries are.
        let is_literal = |parameter: &str| {
            let values = assigned(&command.args, parameter);
            matches!(values, Some([Value::Word(word)]) if self.dialect.parse_number(&word.text).is_some())
        };
        let names = ["level", "lmin", "lmax", "wmin", "wmax"];
        if let Some(bin) = bin
            && self.changes.models.is_empty()
            && names.into_iter().all(is_literal)
        {
            self.literal_bins.insert(Arc::as_ptr(&command), (Arc::clone(&command), bin));
        }
        if let Some(model) = self[scope].models.get_mut(name) {
            model.bin = Some(bin.map(Box::new));
        }
        bin
    }

    /// The card of a bin, which knows the sizes that it is for.
    fn binned_card(&mut self, scope: ScopeId, name: &str) -> Option<Arc<ModelCard>> {
        if let Some(card) = &self[scope].models.get(name)?.binned {
            return Some(Arc::clone(card));
        }
        let bin = self.bin(scope, name);
        let card = Arc::new(ModelCard { bin, ..ModelCard::clone(&*self.card(scope, name)?) });
        if let Some(model) = self[scope].models.get_mut(name) {
            model.binned = Some(Arc::clone(&card));
        }
        Some(card)
    }
}

/// Says that no bin fits, and what the bins of the model cover together.
fn no_bin(model: &str, [length, width]: [f64; 2], bins: &[(String, SizeBin)]) -> String {
    let span = |range: fn(&SizeBin) -> [f64; 2]| {
        bins.iter()
            .map(|(_, bin)| range(bin))
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[least, greatest], [low, high]| {
                [least.min(low), greatest.max(high)]
            })
    };
    let ([l0, l1], [w0, w1]) = (span(|bin| bin.length), span(|bin| bin.width));
    format!(
        "no bin of the model `{model}` is for l={length:e} and w={width:e}; its {} bins lie in \
         l={l0:e} to {l1:e} and w={w0:e} to {w1:e}",
        bins.len()
    )
}
