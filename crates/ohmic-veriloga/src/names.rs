//! Every word of the source as a small number.

use std::collections::HashMap;
use std::sync::Arc;

/// A word of the source: an identifier, a keyword or the text of a string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Name(u32);

/// Declares the keywords as constants, which [`Names::new`] enters in the same order.
macro_rules! keywords {
    ($($constant:ident $word:literal)*) => {
        /// The words with a meaning in the grammar.
        pub(crate) mod keyword {
            use super::Name;

            #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
            enum Position { $($constant),* }

            $(pub(crate) const $constant: Name = Name(Position::$constant as u32);)*

            pub(super) const WORDS: &[&str] = &[$($word),*];
        }
    };
}

// The reserved words come first. `ABSTOL` starts those that are only special in
// some places, where a model may use them as names elsewhere.
keywords! {
    ALIASPARAM "aliasparam"
    ALWAYS "always"
    ANALOG "analog"
    ASSIGN "assign"
    BEGIN "begin"
    BRANCH "branch"
    CASE "case"
    CASEX "casex"
    CASEZ "casez"
    CONNECTMODULE "connectmodule"
    CONNECTRULES "connectrules"
    DEFAULT "default"
    DEFPARAM "defparam"
    DISABLE "disable"
    DISCIPLINE "discipline"
    ELSE "else"
    END "end"
    ENDCASE "endcase"
    ENDDISCIPLINE "enddiscipline"
    ENDFUNCTION "endfunction"
    ENDMODULE "endmodule"
    ENDNATURE "endnature"
    EVENT "event"
    FOR "for"
    FOREVER "forever"
    FUNCTION "function"
    GENERATE "generate"
    GENVAR "genvar"
    GROUND "ground"
    IF "if"
    INITIAL "initial"
    INOUT "inout"
    INPUT "input"
    INTEGER "integer"
    LOCALPARAM "localparam"
    MACROMODULE "macromodule"
    MODULE "module"
    NATURE "nature"
    OR "or"
    OUTPUT "output"
    PARAMETER "parameter"
    PARAMSET "paramset"
    PRIMITIVE "primitive"
    REAL "real"
    REALTIME "realtime"
    REG "reg"
    REPEAT "repeat"
    SIGNED "signed"
    SPECIFY "specify"
    SPECPARAM "specparam"
    STRING "string"
    TASK "task"
    TIME "time"
    WHILE "while"
    WIRE "wire"
    WREAL "wreal"

    ABSTOL "abstol"
    ACCESS "access"
    CONTINUOUS "continuous"
    DDT_NATURE "ddt_nature"
    DISCRETE "discrete"
    DOMAIN "domain"
    EXCLUDE "exclude"
    FLOW "flow"
    FROM "from"
    IDT_NATURE "idt_nature"
    INF "inf"
    POTENTIAL "potential"
    UNITS "units"
}

/// The words that were seen, each once.
#[derive(Debug)]
pub(crate) struct Names {
    numbers: HashMap<Arc<str>, Name>,
    words: Vec<Arc<str>>,
}

impl Names {
    /// Knows the keywords only.
    pub(crate) fn new() -> Self {
        let mut names = Self { numbers: HashMap::new(), words: Vec::new() };
        for word in keyword::WORDS {
            names.enter(word);
        }
        names
    }

    /// The number of `word`, a new one if it was not seen before.
    pub(crate) fn enter(&mut self, word: &str) -> Name {
        if let Some(name) = self.numbers.get(word) {
            return *name;
        }
        let name = Name(self.words.len() as u32);
        let word: Arc<str> = word.into();
        self.words.push(Arc::clone(&word));
        self.numbers.insert(word, name);
        name
    }

    /// The text behind a number.
    pub(crate) fn text(&self, name: Name) -> &str {
        &self.words[name.0 as usize]
    }

    /// The same, to be kept.
    pub(crate) fn shared(&self, name: Name) -> Arc<str> {
        Arc::clone(&self.words[name.0 as usize])
    }

    /// Whether the word cannot name anything in a model.
    pub(crate) fn is_reserved(name: Name) -> bool {
        name.0 < keyword::ABSTOL.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_their_number() {
        let mut names = Names::new();
        assert_eq!(names.enter("analog"), keyword::ANALOG);
        assert_eq!(names.enter("units"), keyword::UNITS);
        let own = names.enter("vth");
        assert_eq!(names.enter("vth"), own);
        assert_eq!(names.text(own), "vth");
        assert!(Names::is_reserved(keyword::WREAL));
        assert!(!Names::is_reserved(keyword::ABSTOL));
        assert!(!Names::is_reserved(own));
    }
}
