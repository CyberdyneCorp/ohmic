//! Commands that simulate, and those that compute new plots from results.

use ohmic_results::raw::INTEGRATED_NOISE;
use ohmic_results::{BALANCE, LOAD_PULL, PERIODIC_NOISE, Quantity, SHOOTING};

use super::stops::Request;
use super::{Done, Interpreter};
use crate::expr::{Window, densities, interpolated, smoothed, transform};
use crate::lexer::words;
use crate::plot::{Plot, stored_name};
use crate::simulator::Outcome;
use crate::value::{Data, Vector};
use crate::variables::Setting;

/// Longest result of `linearize`.
const MAX_POINTS: f64 = 1e8;
/// Tables that follow the main one of an analysis: the harmonics of a periodic
/// steady state, its noise, or a load-pull. That one stays the current plot, as after `pss` in
/// ngspice.
const COMPANIONS: [&str; 5] =
    [SHOOTING[2], BALANCE[1], BALANCE[2], PERIODIC_NOISE[1], LOAD_PULL[1]];

/// Turns noise in V or A into that in V^2 or A^2, as `set sqrnoise` asks for.
fn square(plot: &mut Plot) {
    for vector in &mut plot.vectors {
        if vector.quantity != Quantity::Frequency {
            let squares = vector.data.reals().into_iter().map(|value| value * value);
            vector.data = Data::Real(squares.collect());
            vector.quantity = Quantity::Other;
        }
    }
    plot.kind.push_str(" - (V^2 or A^2)");
}

impl Interpreter<'_> {
    pub(super) fn analysis_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "run" if text.is_empty() => {
                self.prepare_pauses(None);
                let outcome = self.simulator.run_netlist();
                self.keep(outcome)
            }
            "run" => Err("`run` with a file name is not supported; use `write`".to_owned()),
            "op" | "dc" | "ac" | "tran" | "noise" | "tf" | "sens" | "pz" | "sp" | "disto"
            | "pss" | "hb" | "pnoise" | "loadpull" => {
                self.prepare_pauses(None);
                let outcome = self.simulator.analyze(format!("{keyword} {text}").trim_end());
                self.keep(outcome)
            }
            "save" => self.save(text),
            "linearize" => self.linearize(text),
            "cutout" => self.cut_out(text),
            "fft" => self.spectrum(text),
            "psd" => self.power_density(text),
            _ => return None,
        })
    }

    /// Makes plots of results. Those of a failed analysis are kept, as far as
    /// they go, and the error is reported.
    pub(super) fn keep(&mut self, outcome: Outcome) -> Done {
        self.simulated = true;
        // Scripts read here whether the last analysis failed.
        let status = f64::from(u8::from(outcome.error.is_some()));
        self.variables.insert("sim_status".to_owned(), Setting::Number(status));
        if outcome.transient.is_some() {
            self.transient = outcome.transient;
        }
        let waited = self.waiting.take().filter(|_| outcome.continues).map(|(plot, _)| plot);
        for (index, table) in outcome.tables.into_iter().enumerate() {
            let is_companion = COMPANIONS.contains(&table.info.analysis);
            let is_noise = ["noise", INTEGRATED_NOISE].contains(&table.info.analysis);
            let mut plot = Plot::from_table(table);
            if is_noise && self.variables.contains_key("sqrnoise") {
                square(&mut plot);
            }
            self.reduce(&mut plot);
            if let Some(waited) = waited.filter(|_| index == 0) {
                self.plots.extend(waited, plot);
                continue;
            }
            let before = self.plots.current_index();
            self.plots.add(plot);
            if is_companion {
                self.plots.select(before);
            }
        }
        self.waiting = outcome.waits_at.map(|time| (self.plots.current_index(), time));
        self.warn_of_results();
        outcome.error.map_or(Ok(()), Err)
    }

    /// `save v(out) @m1[gm]`: what to keep from the next analyses.
    fn save(&mut self, text: &str) -> Done {
        for name in words(text) {
            self.ask(Request::Save(name));
        }
        if text.is_empty() { Err("name what to save".to_owned()) } else { Ok(()) }
    }

    /// Applies `save` to new results.
    fn reduce(&mut self, plot: &mut Plot) {
        let mut kept: Vec<usize> = Vec::new();
        let saves = self.requests.iter().filter_map(|(_, request)| match request {
            Request::Save(name) => Some(name.clone()),
            Request::Stop(_) => None,
        });
        for name in saves.collect::<Vec<_>>() {
            let quantity = name
                .strip_prefix('@')
                .and_then(|name| name.strip_suffix(']'))
                .and_then(|name| name.split_once('['));
            if let Some((device, quantity)) = quantity {
                match self.simulator.device(device, quantity) {
                    Ok(values) if values.len() == plot.vectors.first().map_or(1, Vector::len) => {
                        kept.push(plot.vectors.len());
                        plot.vectors.push(Vector::new(name, Data::Real(values)));
                    }
                    Ok(_) => self.warn(&format!("`{name}` is not known in this analysis")),
                    Err(error) => self.warn(&format!("`{name}` is not saved: {error}")),
                }
            } else if name == "all" {
                kept.extend(0..plot.vectors.len());
            } else if let Some(at) = plot.position(&name) {
                kept.push(at);
            }
        }
        // One list serves all analyses. Losing everything to it helps nobody.
        if kept.is_empty() {
            return;
        }
        if plot.simulated {
            kept.push(0);
        }
        kept.sort_unstable();
        kept.dedup();
        let mut at = 0;
        plot.vectors.retain(|_| {
            at += 1;
            kept.binary_search(&(at - 1)).is_ok()
        });
    }

    /// Moves transient results to equal time steps, in a new plot.
    fn linearize(&mut self, text: &str) -> Done {
        let plot = self.plots.current();
        if !plot.kind.starts_with("Transient Analysis") {
            let kind = &plot.kind;
            return Err(format!("`linearize` needs transient results, not `{kind}`"));
        }
        let scale = plot.scale().ok_or("the plot has no scale")?.clone();
        let times = scale.data.reals();
        let mut plain = Plot::new(&plot.title, &format!("{} (linearized)", plot.kind));
        let [mut step, mut start, mut stop] =
            self.transient.ok_or("`linearize` needs a transient analysis first")?;
        for (name, value) in
            [("lin-tstart", &mut start), ("lin-tstop", &mut stop), ("lin-tstep", &mut step)]
        {
            if let Some(given) = self.plots.find(name).and_then(|vector| vector.scalar()) {
                *value = given;
            }
        }
        let count = ((stop - start) / step + 1.5).floor();
        if !(2.0..=MAX_POINTS).contains(&count) {
            return Err(format!("steps of {step} from {start} to {stop} give no useful scale"));
        }
        let grid: Vec<f64> = (0..count as usize).map(|at| start + step * at as f64).collect();
        let vectors = if text.is_empty() {
            let all = self.plots.current().vectors.iter();
            all.filter(|vector| vector.len() == times.len()).cloned().collect()
        } else {
            self.vectors(text)?
        };
        plain.vectors.push(Vector { data: Data::Real(grid.clone()), ..scale.clone() });
        for vector in vectors {
            let name = stored_name(&vector.name);
            if name == scale.name {
                continue;
            }
            if vector.len() != times.len() || vector.data.is_complex() {
                return Err(format!("`{}` is not a real vector over time", vector.name));
            }
            let data = Data::Real(interpolated(&times, &vector.data.reals(), &grid));
            plain.vectors.push(Vector { name, data, plot: None, ..vector });
        }
        plain.scale = Some(0);
        self.plots.add_derived(plain);
        Ok(())
    }

    /// `cutout [vector ...]`: the transient results after `cut-tstart` up to
    /// `cut-tstop`, in a new plot.
    fn cut_out(&mut self, text: &str) -> Done {
        let plot = self.plots.current();
        if !plot.kind.starts_with("Transient Analysis") {
            return Err(format!("`cutout` needs transient results, not `{}`", plot.kind));
        }
        let limit = |name: &str| plot.position(name).map(|at| plot.vectors[at].data.extended(0).re);
        let (start, stop) = (limit("cut-tstart"), limit("cut-tstop"));
        let scale = plot.scale().ok_or("the plot has no scale")?.clone();
        let times = scale.data.reals();
        let within = |time: f64| {
            start.is_none_or(|start| time > start) && stop.is_none_or(|stop| time <= stop)
        };
        let rows: Vec<usize> = (0..times.len()).filter(|&row| within(times[row])).collect();
        if rows.is_empty() {
            return Err("there are no results between `cut-tstart` and `cut-tstop`".to_owned());
        }
        let mut part = Plot::new(&plot.title, &format!("{} (cut out)", plot.kind));
        let vectors = if text.is_empty() { plot.vectors.clone() } else { self.vectors(text)? };
        let cut = |vector: &Vector| Vector {
            name: stored_name(&vector.name),
            data: vector.data.pick(rows.iter().copied()),
            plot: None,
            ..vector.clone()
        };
        part.vectors.push(cut(&scale));
        let others = vectors.iter().filter(|vector| stored_name(&vector.name) != scale.name);
        part.vectors.extend(others.filter(|vector| vector.len() == times.len()).map(cut));
        part.scale = Some(0);
        self.plots.add_derived(part);
        Ok(())
    }

    /// `fft vector ...`: amplitudes in a new plot.
    fn spectrum(&mut self, text: &str) -> Done {
        let plot = self.plots.current();
        let title = plot.title.clone();
        let scale = plot.scale().ok_or("the plot has no scale")?.data.reals();
        let window = self.window(Window::Hanning)?;
        let (vectors, signals) = self.signals(text, scale.len())?;
        let (frequencies, spectra) = transform(&scale, &signals, window)?;
        let mut plot = spectral_plot(&title, "Spectrum", frequencies);
        for (vector, spectrum) in vectors.into_iter().zip(spectra) {
            let result = Vector::new(vector.name, Data::Complex(spectrum));
            plot.vectors.push(Vector { quantity: vector.quantity, ..result });
        }
        self.plots.add_derived(plot);
        Ok(())
    }

    /// `psd width vector ...`: power densities in a new plot, smoothed over `width` frequencies.
    fn power_density(&mut self, text: &str) -> Done {
        let usage = "expected `psd width vector ...`, where 1 stands for no smoothing";
        let (width, text) = text.split_once(char::is_whitespace).ok_or(usage)?;
        let width = width.parse::<usize>().ok().filter(|width| *width > 0).ok_or(usage)?;
        let plot = self.plots.current();
        let title = plot.title.clone();
        let scale = plot.scale().ok_or("the plot has no scale")?.data.reals();
        let window = self.window(Window::Hanning)?;
        let (vectors, signals) = self.signals(text, scale.len())?;
        let (frequencies, found) = densities(&scale, &signals, window)?;
        let step = frequencies.get(1).copied().unwrap_or_default();
        let mut plot = spectral_plot(&title, "PSD", frequencies);
        for (vector, density) in vectors.into_iter().zip(found) {
            let power = density.iter().sum::<f64>() * step;
            let (name, rms) = (&vector.name, power.sqrt());
            self.print(&format!("Total power of {name}: {power:e}, rms value: {rms:e}\n"));
            plot.vectors.push(Vector::new(vector.name, Data::Real(smoothed(&density, width))));
        }
        self.plots.add_derived(plot);
        Ok(())
    }

    /// The vectors that `text` names, and their values at `count` times.
    fn signals(
        &mut self,
        text: &str,
        count: usize,
    ) -> Result<(Vec<Vector>, Vec<Vec<f64>>), String> {
        let vectors = self.vectors(text)?;
        if let Some(wrong) = vectors.iter().find(|x| x.len() != count || x.data.is_complex()) {
            return Err(format!("`{}` is not a real vector over time", wrong.name));
        }
        let signals = vectors.iter().map(|vector| vector.data.reals()).collect();
        Ok((vectors, signals))
    }

    /// The window that `set specwindow` chooses.
    pub(super) fn window(&self, default: Window) -> Result<Window, String> {
        match self.variables.get("specwindow") {
            None => Ok(default),
            Some(Setting::Text(name)) => {
                Window::named(name).ok_or_else(|| format!("there is no window `{name}`"))
            }
            Some(_) => Err("`specwindow` must be the name of a window".to_owned()),
        }
    }
}

/// A plot with these frequencies as its scale.
fn spectral_plot(title: &str, kind: &str, frequencies: Vec<f64>) -> Plot {
    let mut plot = Plot::new(title, kind);
    let scale = Vector::new("frequency", Data::Real(frequencies));
    plot.vectors.push(Vector { quantity: Quantity::Frequency, ..scale });
    plot.scale = Some(0);
    plot
}
