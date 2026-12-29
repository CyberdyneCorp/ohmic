//! Names of signals, such as `v(out)`, `v(a,b)`, `i(v1)` or `vdb(out)`.

use crate::{Quantity, Table, TableInfo, Variable};

/// Which real number to take from a complex value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The value itself. Where one real number is needed this is the real
    /// part, as in ngspice.
    Native,
    /// The absolute value: `vm(out)`, `mag(v(out))`.
    Magnitude,
    /// Twenty times the decimal logarithm of the magnitude: `vdb(out)`.
    Decibel,
    /// The angle in radians, from -pi to pi, as in ngspice: `vp(out)`.
    Phase,
    /// The real part: `vr(out)`.
    Real,
    /// The imaginary part: `vi(out)`.
    Imaginary,
}

impl Part {
    /// Extracts this part of `re + j im`.
    #[must_use]
    pub fn of(self, re: f64, im: f64) -> f64 {
        match self {
            Self::Native | Self::Real => re,
            Self::Magnitude => re.hypot(im),
            Self::Decibel => 20.0 * re.hypot(im).log10(),
            Self::Phase => im.atan2(re),
            Self::Imaginary => im,
        }
    }

    /// Reads the letters between `v` or `i` and the parenthesis.
    fn from_suffix(suffix: &str) -> Option<Self> {
        Some(match suffix {
            "" => Self::Native,
            "m" => Self::Magnitude,
            "db" => Self::Decibel,
            "p" => Self::Phase,
            "r" => Self::Real,
            "i" => Self::Imaginary,
            _ => return None,
        })
    }

    /// Reads a function that wraps a whole signal, as in `db(v(out))`.
    fn from_function(name: &str) -> Option<Self> {
        Some(match name {
            "mag" => Self::Magnitude,
            "db" => Self::Decibel,
            "ph" => Self::Phase,
            "re" | "real" => Self::Real,
            "im" | "imag" => Self::Imaginary,
            _ => return None,
        })
    }
}

/// A name resolved against the columns of one table: a column or the
/// difference of two, and the part of the complex value that is wanted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    /// The name and unit of the values this gives.
    pub variable: Variable,
    /// Which part of complex values it takes.
    pub part: Part,
    /// `None` stands for ground.
    plus: Option<usize>,
    minus: Option<usize>,
    complex: bool,
}

impl Signal {
    /// Finds what `name` refers to in a table described by `info`.
    ///
    /// Case and spaces do not matter. A column name always refers to that
    /// column. Otherwise `v(a,b)` is a difference of node voltages, `v(0)` and
    /// `v(gnd)` are zero, a bare node name is its voltage, and `v1#branch` is
    /// `i(v1)`. `vm vdb vp vr vi`, the same with `i`, and `mag db ph re im`
    /// around a signal need a complex table. The error is a sentence.
    ///
    /// ```
    /// # use ohmic_results::{Openings, Quantity, Table, TableInfo, Variable};
    /// use ohmic_results::Signal;
    ///
    /// # let names = ["time", "v(a)", "v(b)"];
    /// # let variables = names.map(|n| Variable { name: n.to_owned(), quantity: Quantity::Other });
    /// # let (title, variables) = (String::new(), variables.to_vec());
    /// # let info = TableInfo { analysis: "tran", title, complex: false, variables };
    /// # let table = Table { info, columns: vec![vec![0.0], vec![5.0], vec![2.0]], complete: true, openings: Openings::default() };
    /// let difference = Signal::resolve(&table.info, "v(a,b)")?;
    /// assert_eq!(difference.values(&table), [3.0]);
    /// assert!(Signal::resolve(&table.info, "v(c)").is_err());
    /// # Ok::<(), String>(())
    /// ```
    pub fn resolve(info: &TableInfo, name: &str) -> Result<Self, String> {
        let wanted = normalize(name);
        if wanted.is_empty() {
            return Err("a signal name is missing".into());
        }
        let signal = resolve_native(info, &wanted).or_else(|| resolve_part(info, &wanted));
        let Some(signal) = signal else {
            return Err(format!("there is no `{}` in the {} results", name.trim(), info.analysis));
        };
        if signal.part != Part::Native && !info.complex {
            return Err(format!(
                "`{}` needs complex results, but the {} results are real",
                name.trim(),
                info.analysis
            ));
        }
        Ok(signal)
    }

    /// The signal that is column `index` of the table.
    #[must_use]
    pub fn column(info: &TableInfo, index: usize) -> Option<Self> {
        let variable = info.variables.get(index)?.clone();
        let complex = info.complex;
        Some(Self { variable, part: Part::Native, plus: Some(index), minus: None, complex })
    }

    /// The column this is, when it is one column taken unchanged.
    #[must_use]
    pub fn as_column(&self) -> Option<usize> {
        if self.part == Part::Native && self.minus.is_none() { self.plus } else { None }
    }

    /// The value in one row of the table: a real and an imaginary part. The
    /// imaginary part is zero for real tables and for every part but
    /// [`Part::Native`].
    #[must_use]
    pub fn at(&self, row: &[f64]) -> [f64; 2] {
        let width = if self.complex { 2 } else { 1 };
        self.combine(|column| {
            let re = row.get(column * width).copied().unwrap_or(f64::NAN);
            let im = if self.complex { row.get(column * 2 + 1).copied() } else { Some(0.0) };
            [re, im.unwrap_or(f64::NAN)]
        })
    }

    /// Every value as one real number. `table` must have the layout this was
    /// resolved against; missing values are NaN.
    #[must_use]
    pub fn values(&self, table: &Table) -> Vec<f64> {
        (0..table.rows()).map(|row| self.in_table(table, row)[0]).collect()
    }

    /// The value in row `row` of `table`, with the parts that [`at`](Self::at)
    /// gives. `table` must have the layout this was resolved against; missing
    /// values are NaN.
    #[must_use]
    pub fn in_table(&self, table: &Table, row: usize) -> [f64; 2] {
        let width = if self.complex { 2 } else { 1 };
        let cell = |column: usize, at: usize| {
            table.columns.get(column).and_then(|values| values.get(at)).copied().unwrap_or(f64::NAN)
        };
        self.combine(|column| {
            let im = if self.complex { cell(column, row * 2 + 1) } else { 0.0 };
            [cell(column, row * width), im]
        })
    }

    /// The value for results that are stored in another way than a [`Table`]: `cell`
    /// gives the real and the imaginary part in a column. The answer is as from
    /// [`at`](Self::at).
    #[must_use]
    pub fn combine(&self, cell: impl Fn(usize) -> [f64; 2]) -> [f64; 2] {
        let [re, im] = self.plus.map_or([0.0; 2], &cell);
        let [re, im] = match self.minus.map(&cell) {
            Some([minus_re, minus_im]) => [re - minus_re, im - minus_im],
            None => [re, im],
        };
        if self.part == Part::Native { [re, im] } else { [self.part.of(re, im), 0.0] }
    }
}

/// Lower case without spaces, so names compare as SPICE does.
pub(crate) fn normalize(name: &str) -> String {
    name.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

fn find_column(info: &TableInfo, name: &str) -> Option<usize> {
    info.variables.iter().position(|variable| normalize(&variable.name) == name)
}

/// Resolves `f(argument)`, a column name, a bare node or `x#branch`.
fn resolve_native(info: &TableInfo, name: &str) -> Option<Signal> {
    if let Some(index) = find_column(info, name) {
        return Signal::column(info, index);
    }
    if let Some((function, arguments)) = split_call(name) {
        return match function {
            "v" => voltage(info, arguments),
            "i" => current(info, arguments),
            _ => None,
        };
    }
    match name.strip_suffix("#branch") {
        Some(device) => current(info, device),
        None => voltage(info, name),
    }
}

/// Resolves `vdb(out)`, `ip(v1)` and `db(v(out))`.
fn resolve_part(info: &TableInfo, name: &str) -> Option<Signal> {
    let (function, arguments) = split_call(name)?;
    let (part, inner) = match Part::from_function(function) {
        // `im(v1)` is the magnitude of a current; `im(i(v1))` is an imaginary part.
        Some(part) if arguments.contains('(') || find_column(info, arguments).is_some() => {
            (part, resolve_native(info, arguments)?)
        }
        _ => {
            let kind = function.chars().next().filter(|c| matches!(c, 'v' | 'i'))?;
            let part = Part::from_suffix(&function[1..])?;
            (part, resolve_native(info, &format!("{kind}({arguments})"))?)
        }
    };
    let quantity = match part {
        Part::Decibel | Part::Phase => Quantity::Other,
        _ => inner.variable.quantity,
    };
    Some(Signal { variable: Variable { name: name.to_owned(), quantity }, part, ..inner })
}

/// Splits `f(arguments)` at the outer parentheses.
fn split_call(name: &str) -> Option<(&str, &str)> {
    let (function, rest) = name.split_once('(')?;
    Some((function, rest.strip_suffix(')')?))
}

/// The current of a device, or into one of its terminals as in `i(m1,g)`.
fn current(info: &TableInfo, device: &str) -> Option<Signal> {
    let device = &device.replacen(',', ":", 1);
    let index = find_column(info, &format!("i({device})"))
        .or_else(|| find_column(info, &format!("{device}#branch")))?;
    Signal::column(info, index)
}

fn voltage(info: &TableInfo, nodes: &str) -> Option<Signal> {
    let node = |name: &str| -> Option<Option<usize>> {
        if matches!(name, "0" | "gnd") {
            return Some(None);
        }
        let bare = || {
            find_column(info, name)
                .filter(|&index| info.variables[index].quantity == Quantity::Voltage)
        };
        find_column(info, &format!("v({name})")).or_else(bare).map(Some)
    };
    let (plus, minus) = match nodes.split_once(',') {
        Some((plus, minus)) => (node(plus)?, node(minus)?),
        None => (node(nodes)?, None),
    };
    if let (Some(index), None) = (plus, minus) {
        return Signal::column(info, index);
    }
    let variable = Variable { name: format!("v({nodes})"), quantity: Quantity::Voltage };
    Some(Signal { variable, part: Part::Native, plus, minus, complex: info.complex })
}

#[cfg(test)]
mod tests {
    use crate::Openings;

    use super::*;

    fn info(complex: bool) -> TableInfo {
        let variable = |name: &str, quantity| Variable { name: name.into(), quantity };
        TableInfo {
            analysis: if complex { "ac" } else { "tran" },
            title: String::new(),
            complex,
            variables: vec![
                variable("time", Quantity::Time),
                variable("V(out)", Quantity::Voltage),
                variable("v(x1.b)", Quantity::Voltage),
                variable("i(V1)", Quantity::Current),
            ],
        }
    }

    fn real(name: &str) -> f64 {
        Signal::resolve(&info(false), name).unwrap().at(&[1.0, 5.0, 3.0, 7.0])[0]
    }

    #[test]
    fn plain_names() {
        for (name, value) in [
            ("time", 1.0),
            ("v(OUT)", 5.0),
            (" V ( out ) ", 5.0),
            ("out", 5.0),
            ("v(out, x1.b)", 2.0),
            ("v(out,0)", 5.0),
            ("v(0,out)", -5.0),
            ("v(gnd)", 0.0),
            ("i(v1)", 7.0),
            ("v1#branch", 7.0),
        ] {
            assert_eq!(real(name), value, "{name}");
        }
    }

    #[test]
    fn unknown_names_are_reported() {
        for name in
            ["v(nope)", "nope", "v(out", "i(out)", "v(out,x1.b,0)", "vx(out)", "q(out)", "v()"]
        {
            let message = Signal::resolve(&info(true), name).unwrap_err();
            assert!(message.contains(name), "{message}");
        }
        assert!(Signal::resolve(&info(false), "").is_err());
        assert!(Signal::resolve(&info(false), "\u{e9}(out)").is_err());
        let message = Signal::resolve(&info(false), "vdb(out)").unwrap_err();
        assert!(message.contains("complex"), "{message}");
    }

    #[test]
    fn parts_of_complex_values() {
        // time = 1, v(out) = 3 + 4j, v(x1.b) = 3, i(v1) = -2j
        let row = [1.0, 0.0, 3.0, 4.0, 3.0, 0.0, 0.0, -2.0];
        let at = |name: &str| Signal::resolve(&info(true), name).unwrap().at(&row);
        assert_eq!(at("v(out)"), [3.0, 4.0]);
        assert_eq!(at("vm(out)"), [5.0, 0.0]);
        assert_eq!(at("vr(out)"), [3.0, 0.0]);
        assert_eq!(at("vi(out)"), [4.0, 0.0]);
        assert_eq!(at("vm(out,x1.b)"), [4.0, 0.0]);
        assert_eq!(at("im(v1)"), [2.0, 0.0]);
        assert_eq!(at("im(i(v1))"), [-2.0, 0.0]);
        assert_eq!(at("ip(v1)"), [-std::f64::consts::FRAC_PI_2, 0.0]);
        assert!((at("db(v(out))")[0] - 13.979_400_086_720_377).abs() < 1e-12);
        assert_eq!(at("vdb(out)"), at("db(v(out))"));
        let signal = Signal::resolve(&info(true), "v(out,x1.b)").unwrap();
        let elsewhere = |column: usize| [row[column * 2], row[column * 2 + 1]];
        assert_eq!(signal.combine(elsewhere), [0.0, 4.0]);
    }

    #[test]
    fn whole_columns() {
        let table = Table {
            info: info(true),
            columns: vec![
                vec![1.0, 0.0, 2.0, 0.0],
                vec![3.0, 4.0, 0.0, 1.0],
                vec![0.0; 4],
                vec![0.0; 4],
            ],
            complete: true,
            openings: Openings::default(),
        };
        let values = |name| Signal::resolve(&table.info, name).unwrap().values(&table);
        assert_eq!(values("vm(out)"), [5.0, 1.0]);
        assert_eq!(values("v(out)"), [3.0, 0.0]);
        assert_eq!(table.scale(), Some(vec![1.0, 2.0]));
    }
}
