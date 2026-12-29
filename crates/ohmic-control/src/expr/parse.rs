//! Turns the text of an expression into a tree.

use ohmic_base::parse_number;

/// Deepest nesting, which keeps recursion within the stack.
const MAX_DEPTH: usize = 60;

/// Most operators in one line. `a+b+c` nests to the left, so a very long sum
/// would use up the stack as well.
const MAX_OPERATORS: usize = 2000;

/// An operator between two values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Or,
    And,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    /// `a,b`: the complex number a + jb.
    Pair,
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Power,
}

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    /// A vector, such as `out`, `v(out)`, `tran1.x` or `@m1[gm]`.
    Name(String),
    Call(String, Vec<Self>),
    Negate(Box<Self>),
    Not(Box<Self>),
    Binary(Operator, Box<Self>, Box<Self>),
    /// `a[i]` or `a[i,j]`.
    Index(Box<Self>, Box<Self>, Option<Box<Self>>),
    /// `a[[x,y]]`: where the scale lies between x and y.
    Between(Box<Self>, Box<Self>, Option<Box<Self>>),
    Choose(Box<Self>, Box<Self>, Box<Self>),
}

/// An expression with its text, which names its value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Parsed {
    pub(crate) text: String,
    pub(crate) expr: Expr,
}

/// Reads one expression, which must take up the whole text.
pub(crate) fn parse(text: &str) -> Result<Expr, String> {
    let mut all = parse_all(text)?;
    match (all.pop(), all.is_empty()) {
        (Some(only), true) => Ok(only.expr),
        (Some(extra), false) => Err(format!("unexpected `{}` in `{}`", extra.text, text.trim())),
        (None, _) => Err("an expression is missing".to_owned()),
    }
}

/// Reads expressions separated by spaces, as `print` takes them. As in
/// ngspice `a -b` is one expression, a difference.
pub(crate) fn parse_all(text: &str) -> Result<Vec<Parsed>, String> {
    let mut parser = Parser { text, at: 0, depth: 0, operators: 0, open: 0 };
    let mut found = Vec::new();
    loop {
        // Commas may separate the expressions too.
        while parser.eat(",") {}
        let start = parser.at;
        if start == text.len() {
            return Ok(found);
        }
        let expr = parser.expression()?;
        found.push(Parsed { text: text[start..parser.at].trim().to_owned(), expr });
        parser.space();
    }
}

/// The function that `vdb(node)` and its relatives apply to `v(node)`.
fn voltage_part(function: &str) -> Option<&'static str> {
    Some(match function {
        "vm" => "mag",
        "vdb" => "db",
        "vp" => "ph",
        "vr" => "real",
        "vi" => "imag",
        "vg" | "gd" => "group_delay",
        _ => return None,
    })
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
    operators: usize,
    /// How many `?` and `[` wait for what may be a `:`, which is then no part of a name.
    open: usize,
}

type Parse = Result<Expr, String>;

fn binary(operator: Operator, left: Expr, right: Expr) -> Expr {
    Expr::Binary(operator, Box::new(left), Box::new(right))
}

/// Characters of names besides letters and digits.
fn in_name(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '.' | '#' | '$' | '@' | '!' | '\\')
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn space(&mut self) {
        self.at = self.text.len() - self.rest().trim_start().len();
    }

    /// Takes `symbol` if it comes next.
    fn eat(&mut self, symbol: &str) -> bool {
        self.space();
        let found = self.rest().starts_with(symbol);
        if found {
            self.at += symbol.len();
            self.space();
        }
        found
    }

    /// Counts an operator.
    fn count(&mut self) -> Result<(), String> {
        self.operators += 1;
        if self.operators > MAX_OPERATORS {
            return Err(format!("the expression has more than {MAX_OPERATORS} operators"));
        }
        Ok(())
    }

    /// Takes one of the words or symbols if it comes next.
    fn operator(&mut self, known: &[(&str, Operator)]) -> Option<Operator> {
        self.space();
        for (symbol, operator) in known {
            let is_word = symbol.starts_with(char::is_alphabetic);
            let Some(after) = self.rest().strip_prefix(symbol) else { continue };
            // The word `and` must not match the start of a name.
            if is_word && after.starts_with(in_name) {
                continue;
            }
            self.at += symbol.len();
            self.space();
            return Some(*operator);
        }
        None
    }

    fn expect(&mut self, symbol: &str) -> Result<(), String> {
        if self.eat(symbol) {
            return Ok(());
        }
        Err(match self.rest().split_whitespace().next() {
            Some(found) => format!("expected `{symbol}` before `{found}` in `{}`", self.text),
            None => format!("expected `{symbol}` at the end of `{}`", self.text),
        })
    }

    /// `condition ? yes : no`, the loosest operator.
    fn expression(&mut self) -> Parse {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!("the expression nests more than {MAX_DEPTH} levels deep"));
        }
        let condition = self.disjunction()?;
        let result = if self.eat("?") {
            self.open += 1;
            let yes = self.expression()?;
            self.open -= 1;
            self.expect(":")?;
            let no = self.expression()?;
            Expr::Choose(Box::new(condition), Box::new(yes), Box::new(no))
        } else {
            condition
        };
        self.depth -= 1;
        Ok(result)
    }

    /// Operators of one level, which group from left to right.
    fn level(&mut self, known: &[(&str, Operator)], next: fn(&mut Self) -> Parse) -> Parse {
        let mut left = next(self)?;
        while let Some(operator) = self.operator(known) {
            self.count()?;
            left = binary(operator, left, next(self)?);
        }
        Ok(left)
    }

    fn disjunction(&mut self) -> Parse {
        let known = [("||", Operator::Or), ("|", Operator::Or), ("or", Operator::Or)];
        self.level(&known, Self::conjunction)
    }

    fn conjunction(&mut self) -> Parse {
        let known = [("&&", Operator::And), ("&", Operator::And), ("and", Operator::And)];
        self.level(&known, Self::comparison)
    }

    fn comparison(&mut self) -> Parse {
        let known = [
            ("<>", Operator::NotEqual),
            ("><", Operator::NotEqual),
            ("!=", Operator::NotEqual),
            ("<=", Operator::LessEqual),
            (">=", Operator::GreaterEqual),
            ("==", Operator::Equal),
            ("=", Operator::Equal),
            ("<", Operator::Less),
            (">", Operator::Greater),
            ("eq", Operator::Equal),
            ("ne", Operator::NotEqual),
            ("lt", Operator::Less),
            ("le", Operator::LessEqual),
            ("gt", Operator::Greater),
            ("ge", Operator::GreaterEqual),
        ];
        self.level(&known, Self::negation)
    }

    /// `not a` and `~a` bind less tightly than arithmetic.
    fn negation(&mut self) -> Parse {
        if self.operator(&[("~", Operator::Or), ("not", Operator::Or)]).is_some() {
            return self.nested(Self::negation).map(|inner| Expr::Not(Box::new(inner)));
        }
        self.sum()
    }

    fn sum(&mut self) -> Parse {
        self.level(&[("+", Operator::Add), ("-", Operator::Subtract)], Self::product)
    }

    fn product(&mut self) -> Parse {
        let known = [("*", Operator::Multiply), ("/", Operator::Divide), ("%", Operator::Modulo)];
        self.level(&known, Self::signed)
    }

    /// A sign binds less tightly than a power: `-2^2` is -4.
    fn signed(&mut self) -> Parse {
        if self.eat("-") {
            return self.nested(Self::signed).map(|inner| Expr::Negate(Box::new(inner)));
        }
        if self.eat("+") {
            return self.nested(Self::signed);
        }
        self.power()
    }

    /// `a^b^c` is `a^(b^c)`.
    fn power(&mut self) -> Parse {
        let base = self.indexed()?;
        if self.eat("**") || self.eat("^") {
            return Ok(binary(Operator::Power, base, self.nested(Self::signed)?));
        }
        Ok(base)
    }

    fn nested(&mut self, inner: fn(&mut Self) -> Parse) -> Parse {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!("the expression nests more than {MAX_DEPTH} levels deep"));
        }
        let result = inner(self);
        self.depth -= 1;
        result
    }

    fn indexed(&mut self) -> Parse {
        let mut value = self.primary()?;
        let mut indices = 0;
        // `a [1]` would be two expressions, so there is no space before `[`.
        while self.rest().starts_with('[') {
            indices += 1;
            if indices > MAX_DEPTH {
                return Err(format!("more than {MAX_DEPTH} indices follow each other"));
            }
            let double = self.rest().starts_with("[[");
            self.at += if double { 2 } else { 1 };
            self.open += 1;
            let from = Box::new(self.expression()?);
            self.open -= 1;
            let to = if self.eat(",") || self.eat(":") {
                Some(Box::new(self.expression()?))
            } else {
                None
            };
            self.expect("]")?;
            if double {
                self.expect("]")?;
                value = Expr::Between(Box::new(value), from, to);
            } else {
                value = Expr::Index(Box::new(value), from, to);
            }
            // `expect` skipped the space that ends the expression.
            if self.text[..self.at].ends_with(char::is_whitespace) {
                break;
            }
        }
        Ok(value)
    }

    fn primary(&mut self) -> Parse {
        self.space();
        let Some(first) = self.rest().chars().next() else {
            return Err(format!("the expression `{}` is not complete", self.text.trim()));
        };
        match first {
            '(' => self.parenthesis(),
            '"' | '\'' => self.quoted(first),
            '@' => self.device(),
            _ if first.is_ascii_digit()
                || (first == '.' && self.rest()[1..].starts_with(|c: char| c.is_ascii_digit())) =>
            {
                self.number()
            }
            _ if in_name(first) => self.name(),
            _ => Err(format!("unexpected `{first}` in `{}`", self.text.trim())),
        }
    }

    fn parenthesis(&mut self) -> Parse {
        self.expect("(")?;
        let mut value = self.expression()?;
        if self.eat(",") {
            value = binary(Operator::Pair, value, self.expression()?);
        }
        self.expect(")")?;
        Ok(value)
    }

    /// Quotes protect names that look like something else.
    fn quoted(&mut self, quote: char) -> Parse {
        let rest = &self.rest()[1..];
        let Some(length) = rest.find(quote) else {
            return Err(format!("a quote in `{}` is not closed", self.text.trim()));
        };
        let name = rest[..length].to_owned();
        self.at += length + 2;
        Ok(Expr::Name(name))
    }

    /// `@device[parameter]`.
    fn device(&mut self) -> Parse {
        let rest = self.rest();
        let length =
            rest[1..].find(|c: char| !(in_name(c) || c == ':')).map_or(rest.len(), |at| at + 1);
        let end = if rest[length..].starts_with('[') {
            rest.find(']').map(|at| at + 1)
        } else {
            Some(length)
        };
        let Some(end) = end else {
            return Err(format!("expected `]` after `{rest}`"));
        };
        let name = rest[..end].to_owned();
        self.at += end;
        Ok(Expr::Name(name))
    }

    fn number(&mut self) -> Parse {
        let rest = self.rest();
        let digits =
            |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let mut length = digits(rest);
        let mut digits_end = None;
        if rest[length..].starts_with('.') {
            length += 1 + digits(&rest[length + 1..]);
        }
        if rest[length..].starts_with(['e', 'E']) {
            let after = &rest[length + 1..];
            let sign = usize::from(after.starts_with(['+', '-']));
            let exponent = digits(&after[sign..]);
            if exponent > 0 {
                length += 1 + sign + exponent;
                digits_end = Some(length);
            }
        }
        // A scale factor or a unit. After an exponent ngspice reads only a unit.
        let letters = &rest[length..];
        length += letters.len()
            - letters.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_').len();
        let text = &rest[..length];
        let value = parse_number(&rest[..digits_end.unwrap_or(length)])
            .ok_or_else(|| format!("`{text}` is not a number"))?;
        self.at += length;
        Ok(Expr::Number(value))
    }

    fn name(&mut self) -> Parse {
        let rest = self.rest();
        let mut length = rest.find(|c: char| !in_name(c)).unwrap_or(rest.len());
        // `m1:power` and `m1:g#branch` are results of `.probe`.
        while self.open == 0
            && rest[length..].strip_prefix(':').is_some_and(|t| t.starts_with(in_name))
        {
            let after = &rest[length + 1..];
            length += 1 + after.find(|c: char| !in_name(c)).unwrap_or(after.len());
        }
        // `tran1.@m1[gm]` names a device quantity in a plot.
        if let Some(at) = rest[..length].find(".@") {
            let end = rest[at..].find(']').ok_or_else(|| format!("expected `]` after `{rest}`"))?;
            length = at + end + 1;
        }
        let name = rest[..length].to_owned();
        self.at += length;
        if !self.rest().starts_with('(') {
            return Ok(Expr::Name(name));
        }
        let function = name.rsplit('.').next().unwrap_or(&name);
        if matches!(function, "v" | "i") {
            return self.output(&name);
        }
        if let Some(part) = voltage_part(function) {
            let prefix = &name[..name.len() - function.len()];
            let inner = self.output(&format!("{prefix}v"))?;
            return Ok(Expr::Call(part.to_owned(), vec![inner]));
        }
        self.at += 1;
        let mut arguments = Vec::new();
        if !self.eat(")") {
            loop {
                arguments.push(self.expression()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect_end()?;
        }
        Ok(Expr::Call(name, arguments))
    }

    /// A closing parenthesis, keeping the space after it: it can end the
    /// expression before `[`.
    fn expect_end(&mut self) -> Result<(), String> {
        self.space();
        if self.rest().starts_with(')') {
            self.at += 1;
            return Ok(());
        }
        self.expect(")")
    }

    /// `v(node)`, `v(a,b)` or `i(v1)`. Node names may hold any character, as
    /// in `v(net-1)` or `v(3)`.
    fn output(&mut self, function: &str) -> Parse {
        let rest = &self.rest()[1..];
        let Some(length) = rest.find(')') else {
            return Err(format!("expected `)` after `{function}({rest}`"));
        };
        let inside = rest[..length].to_owned();
        self.at += length + 2;
        let name = |node: &str| Expr::Name(format!("{function}({})", node.trim()));
        match inside.split_once(',') {
            // The current into a terminal.
            Some((device, terminal)) if function.ends_with('i') => {
                Ok(name(&format!("{}:{}", device.trim(), terminal.trim())))
            }
            Some((plus, minus)) => Ok(binary(Operator::Subtract, name(plus), name(minus))),
            None if inside.trim().is_empty() => Err(format!("`{function}()` names nothing")),
            None => Ok(name(&inside)),
        }
    }
}
