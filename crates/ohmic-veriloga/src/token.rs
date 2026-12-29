//! Words, numbers and signs.

use crate::names::Name;
use crate::source::Place;

/// Punctuation and operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    OpenParen,
    CloseParen,
    OpenBracket,
    CloseBracket,
    OpenBrace,
    CloseBrace,
    /// `'{`
    OpenList,
    /// `(*`
    OpenAttribute,
    /// `*)`
    CloseAttribute,
    Comma,
    Semicolon,
    Colon,
    Question,
    Dot,
    At,
    Hash,
    Assign,
    /// `<+`
    Contribute,
    Plus,
    Minus,
    Star,
    Power,
    Slash,
    Percent,
    Not,
    Tilde,
    And,
    AndAnd,
    Or,
    OrOr,
    Xor,
    /// `~^` or `^~`
    Xnor,
    /// `~&`
    Nand,
    /// `~|`
    Nor,
    Equal,
    NotEqual,
    /// `===`
    Same,
    /// `!==`
    NotSame,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    ShiftLeft,
    ShiftRight,
    /// `<<<`
    ShiftLeftSigned,
    /// `>>>`
    ShiftRightSigned,
    /// A sign of SystemVerilog alone, by its place in [`SYSTEM_SIGNS`].
    System(u8),
}

/// The signs that SystemVerilog adds. A longer one comes before its own beginning.
pub(crate) const SYSTEM_SIGNS: &[&str] = &[
    "<<<=", ">>>=", "|->", "|=>", "->>", "<->", "<<=", ">>=", "==?", "!=?", "->", "++", "--", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "::", ".*", "##", "'(", "``", "$",
];

/// Joins two words in the text of a macro.
pub(crate) const PASTE: &str = "``";

/// Every sign as it is written. A longer one comes before its own beginning.
pub(crate) const SIGNS: &[(&str, Sign)] = &[
    ("<<<", Sign::ShiftLeftSigned),
    (">>>", Sign::ShiftRightSigned),
    ("===", Sign::Same),
    ("!==", Sign::NotSame),
    ("'{", Sign::OpenList),
    ("(*", Sign::OpenAttribute),
    ("*)", Sign::CloseAttribute),
    ("<+", Sign::Contribute),
    ("**", Sign::Power),
    ("&&", Sign::AndAnd),
    ("||", Sign::OrOr),
    ("~^", Sign::Xnor),
    ("^~", Sign::Xnor),
    ("~&", Sign::Nand),
    ("~|", Sign::Nor),
    ("==", Sign::Equal),
    ("!=", Sign::NotEqual),
    ("<=", Sign::LessEqual),
    (">=", Sign::GreaterEqual),
    ("<<", Sign::ShiftLeft),
    (">>", Sign::ShiftRight),
    ("(", Sign::OpenParen),
    (")", Sign::CloseParen),
    ("[", Sign::OpenBracket),
    ("]", Sign::CloseBracket),
    ("{", Sign::OpenBrace),
    ("}", Sign::CloseBrace),
    (",", Sign::Comma),
    (";", Sign::Semicolon),
    (":", Sign::Colon),
    ("?", Sign::Question),
    (".", Sign::Dot),
    ("@", Sign::At),
    ("#", Sign::Hash),
    ("=", Sign::Assign),
    ("+", Sign::Plus),
    ("-", Sign::Minus),
    ("*", Sign::Star),
    ("/", Sign::Slash),
    ("%", Sign::Percent),
    ("!", Sign::Not),
    ("~", Sign::Tilde),
    ("&", Sign::And),
    ("|", Sign::Or),
    ("^", Sign::Xor),
    ("<", Sign::Less),
    (">", Sign::Greater),
];

impl Sign {
    /// How it is written.
    pub(crate) fn text(self) -> &'static str {
        if let Self::System(at) = self {
            return SYSTEM_SIGNS.get(at as usize).copied().unwrap_or("");
        }
        SIGNS.iter().find(|(_, sign)| *sign == self).map_or("", |(text, _)| text)
    }
}

/// Why characters form no token. Text that is left out by `` `ifdef `` may contain
/// such characters, so this is an error only where it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flaw {
    Character,
    OpenComment,
    OpenString,
    NumberSuffix,
    Exponent,
    Digits,
    UnknownBits,
    IntegerRange,
    /// `` `" ``, which makes a text of the arguments of a macro.
    Stringify,
}

impl Flaw {
    /// What to say about it, and how to fix it.
    pub(crate) const fn explain(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Character => ("this character has no meaning here", None),
            Self::Stringify => ("a text made from the arguments of a macro is not supported", None),
            Self::OpenComment => ("this comment is never closed", Some("close it with `*/`")),
            Self::OpenString => ("this text is not closed on its line", Some("close it with `\"`")),
            Self::NumberSuffix => (
                "this number ends in letters",
                Some("scale factors are T, G, M, K, k, m, u, n, p, f and a"),
            ),
            Self::Exponent => ("this number has no digits after `e`", None),
            Self::Digits => ("the digits do not fit the base of this number", None),
            Self::UnknownBits => ("bits that are `x` or `z` do not exist in analog models", None),
            Self::IntegerRange => {
                ("this whole number needs more than 32 bits", Some("write it with a decimal point"))
            }
        }
    }
}

/// A word, number or sign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Token {
    /// An identifier or keyword.
    Word(Name),
    /// A name with a dollar sign in front, which is part of the text.
    System(Name),
    /// A name with an accent grave in front, which is not part of the text.
    Directive(Name),
    Integer(i32),
    Real(f64),
    /// A string without its quotes.
    Text(Name),
    Sign(Sign),
    Flawed(Flaw),
    /// The end of a directive that is left to the compiler, only in digital Verilog.
    LineEnd,
    /// Nothing more follows.
    End,
}

/// A token of the source.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lexeme {
    pub(crate) token: Token,
    pub(crate) place: Place,
    /// Whether a line begins here. Only directives care about lines.
    pub(crate) first: bool,
}
