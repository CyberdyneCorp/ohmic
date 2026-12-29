//! Modules and declarations.

use super::Parser;
use crate::names::keyword;
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::token::{Sign, Token};
use crate::tree::{
    AliasTarget, Attribute, Bound, BoundEnd, BoundSet, Direction, Ends, Function, Item, Module,
    Parameter, Parameters, TypeWord, Variable, Variables, Word,
};

impl Parser<'_> {
    pub(super) fn module(&mut self) -> Checked<()> {
        self.advance();
        let name = self.word()?;
        let mut module = Module { name, ports: Vec::new(), items: Vec::new() };
        if self.accept(Sign::Hash) {
            self.expect(Sign::OpenParen)?;
            self.header_parameters(&mut module.items)?;
        }
        if self.accept(Sign::OpenParen) && !self.accept(Sign::CloseParen) {
            self.ports(&mut module)?;
        }
        self.expect(Sign::Semicolon)?;
        while !self.accept_word(keyword::ENDMODULE) {
            self.module_item(&mut module.items)?;
        }
        self.tree.modules.push(module);
        Ok(())
    }

    /// `parameter real a = 1, parameter b = 2)`
    fn header_parameters(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        loop {
            let attributes = self.attributes()?;
            self.expect_word(keyword::PARAMETER)?;
            let kind = self.type_word()?;
            let mut list = vec![self.parameter()?];
            while self.is_sign(Sign::Comma)
                && self.second() != Token::Word(keyword::PARAMETER)
                && self.second() != Token::Sign(Sign::OpenAttribute)
            {
                self.advance();
                list.push(self.parameter()?);
            }
            items.push(Item::Parameters(Parameters { attributes, is_local: false, kind, list }));
            if !self.accept(Sign::Comma) {
                return self.expect(Sign::CloseParen);
            }
        }
    }

    /// The ports up to the closing parenthesis, as names or as whole declarations
    /// such as `inout electrical a, b`.
    fn ports(&mut self, module: &mut Module) -> Checked<()> {
        let mut direction = None;
        let mut discipline = None;
        module.ports = self.list(|parser| {
            parser.attributes()?;
            if let Some(found) = parser.direction() {
                direction = Some(found);
                discipline = None;
                parser.no_vector()?;
                if matches!(parser.second(), Token::Word(_)) {
                    discipline = Some(parser.word()?);
                    parser.no_vector()?;
                }
            }
            let port = parser.word()?;
            parser.no_vector()?;
            module.items.extend(direction.map(|direction| Item::Ports(direction, vec![port])));
            module.items.extend(discipline.map(|discipline| Item::Nodes(discipline, vec![port])));
            Ok(port)
        })?;
        self.expect(Sign::CloseParen)
    }

    fn direction(&mut self) -> Option<Direction> {
        let direction = match self.token() {
            Token::Word(keyword::INPUT) => Direction::In,
            Token::Word(keyword::OUTPUT) => Direction::Out,
            Token::Word(keyword::INOUT) => Direction::Both,
            _ => return None,
        };
        self.advance();
        Some(direction)
    }

    pub(super) fn no_vector(&self) -> Checked<()> {
        if self.is_sign(Sign::OpenBracket) {
            return self.unsupported("a vector of nodes");
        }
        Ok(())
    }

    fn node_names(&mut self) -> Checked<Vec<Word>> {
        self.no_vector()?;
        let names = self.list(|parser| {
            let name = parser.word()?;
            parser.no_vector()?;
            if parser.is_sign(Sign::Assign) {
                return parser.unsupported("a starting value for a node");
            }
            Ok(name)
        })?;
        self.expect(Sign::Semicolon)?;
        Ok(names)
    }

    fn module_item(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        let attributes = self.attributes()?;
        let Token::Word(name) = self.token() else {
            return Err(self.expected("a declaration, `analog` or `endmodule`"));
        };
        if let Some(direction) = self.direction() {
            // `inout electrical a, b;` gives the discipline as well.
            let discipline = match self.second() {
                Token::Word(_) => Some(self.word()?),
                _ => None,
            };
            let names = self.node_names()?;
            items.extend(discipline.map(|discipline| Item::Nodes(discipline, names.clone())));
            items.push(Item::Ports(direction, names));
            return Ok(());
        }
        if self.names.text(name) == crate::PART {
            self.advance();
            items.push(Item::Part(self.word()?.name));
            return self.expect(Sign::Semicolon);
        }
        match name {
            keyword::GROUND => {
                self.advance();
                if matches!(self.second(), Token::Word(_)) {
                    let discipline = self.word()?;
                    let names = self.node_names()?;
                    items.push(Item::Nodes(discipline, names.clone()));
                    items.push(Item::Ground(names));
                } else {
                    items.push(Item::Ground(self.node_names()?));
                }
            }
            keyword::BRANCH => items.push(self.branches()?),
            keyword::ALIASPARAM => items.push(self.alias()?),
            keyword::ANALOG => items.push(self.analog()?),
            keyword::DEFPARAM => items.push(self.overrides()?),
            _ => match self.declaration(attributes)? {
                Some(item) => items.push(item),
                None => items.push(self.nodes()?),
            },
        }
        Ok(())
    }

    /// `electrical a, b;`, or something that is not supported.
    fn nodes(&mut self) -> Checked<Item> {
        if let Token::Word(name) = self.token() {
            let refused = [
                (keyword::GENVAR, "`genvar`"),
                (keyword::GENERATE, "`generate`"),
                (keyword::FOR, "a loop that generates parts of a module"),
                (keyword::IF, "a condition that generates parts of a module"),
                (keyword::CASE, "a condition that generates parts of a module"),
                (keyword::SPECPARAM, "`specparam`"),
                (keyword::SPECIFY, "`specify`"),
                (keyword::EVENT, "`event`"),
                (keyword::INITIAL, "the digital block `initial`"),
                (keyword::ALWAYS, "the digital block `always`"),
                (keyword::ASSIGN, "the digital statement `assign`"),
                (keyword::REG, "the digital type `reg`"),
                (keyword::WIRE, "the digital type `wire`"),
                (keyword::WREAL, "the digital type `wreal`"),
                (keyword::TASK, "the digital `task`"),
                (keyword::FUNCTION, "a digital function"),
            ];
            if let Some((_, what)) = refused.iter().find(|(word, _)| *word == name) {
                return self.unsupported(what);
            }
        }
        let word = self.word()?;
        let is_named = matches!(self.token(), Token::Word(_));
        if self.is_sign(Sign::Hash) || is_named && self.second() == Token::Sign(Sign::OpenParen) {
            return self.instances(word).map(Item::Instances);
        }
        if is_named && self.is_array_of_modules() {
            return self.unsupported("an array of modules");
        }
        Ok(Item::Nodes(word, self.node_names()?))
    }

    fn branches(&mut self) -> Checked<Item> {
        self.expect_word(keyword::BRANCH)?;
        self.expect(Sign::OpenParen)?;
        let ends = if self.accept(Sign::Less) {
            let port = self.word()?;
            self.expect(Sign::Greater)?;
            Ends::Port(port)
        } else {
            let first = self.word()?;
            self.no_vector()?;
            let second = if self.accept(Sign::Comma) { Some(self.word()?) } else { None };
            self.no_vector()?;
            Ends::Nodes(first, second)
        };
        self.expect(Sign::CloseParen)?;
        Ok(Item::Branches(ends, self.node_names()?))
    }

    fn alias(&mut self) -> Checked<Item> {
        self.expect_word(keyword::ALIASPARAM)?;
        let alias = self.word()?;
        self.expect(Sign::Assign)?;
        let target = match self.token() {
            Token::System(name) => {
                let place = self.place();
                self.advance();
                AliasTarget::System(Word { name, place })
            }
            _ => AliasTarget::Parameter(self.word()?),
        };
        self.expect(Sign::Semicolon)?;
        Ok(Item::Alias(alias, target))
    }

    fn analog(&mut self) -> Checked<Item> {
        self.expect_word(keyword::ANALOG)?;
        if self.accept_word(keyword::INITIAL) {
            return Ok(Item::AnalogInitial(self.statement()?));
        }
        if self.accept_word(keyword::FUNCTION) {
            return Ok(Item::Function(self.function()?));
        }
        Ok(Item::Analog(self.statement()?))
    }

    fn function(&mut self) -> Checked<Function> {
        let kind = self.type_word()?.unwrap_or(TypeWord::Real);
        let name = self.word()?;
        if self.is_sign(Sign::OpenParen) {
            return self.unsupported("a list of arguments in the head of a function");
        }
        self.expect(Sign::Semicolon)?;
        let items = self.local_items()?;
        let body = self.statement()?;
        self.expect_word(keyword::ENDFUNCTION)?;
        Ok(Function { name, kind, items, body })
    }

    /// Declarations at the beginning of a block or function.
    pub(super) fn local_items(&mut self) -> Checked<Vec<Item>> {
        let mut items = Vec::new();
        loop {
            // Attributes may also belong to the first statement, where they mean
            // nothing.
            let attributes = self.attributes()?;
            if let Some(direction) = self.direction() {
                if self.is_sign(Sign::OpenBracket) {
                    return self.unsupported("an array as an argument of a function");
                }
                items.push(Item::Ports(direction, self.list(Self::word)?));
                self.expect(Sign::Semicolon)?;
                continue;
            }
            match self.declaration(attributes)? {
                Some(item) => items.push(item),
                None => return Ok(items),
            }
        }
    }

    /// Parameters or variables, if that is what follows.
    fn declaration(&mut self, attributes: Vec<Attribute>) -> Checked<Option<Item>> {
        let is_local = self.is_word(keyword::LOCALPARAM);
        if is_local || self.is_word(keyword::PARAMETER) {
            self.advance();
            let kind = self.type_word()?;
            let list = self.list(Self::parameter)?;
            self.expect(Sign::Semicolon)?;
            return Ok(Some(Item::Parameters(Parameters { attributes, is_local, kind, list })));
        }
        let Some(kind) = self.type_word()? else { return Ok(None) };
        let list = self.list(|parser| {
            let name = parser.word()?;
            let range = parser.range()?;
            let value = if parser.accept(Sign::Assign) { Some(parser.expression()?) } else { None };
            Ok(Variable { name, range, value })
        })?;
        self.expect(Sign::Semicolon)?;
        Ok(Some(Item::Variables(Variables { attributes, kind, list })))
    }

    fn type_word(&mut self) -> Checked<Option<TypeWord>> {
        let kind = match self.token() {
            Token::Word(keyword::REAL) => TypeWord::Real,
            Token::Word(keyword::INTEGER) => TypeWord::Integer,
            Token::Word(keyword::STRING) => TypeWord::Text,
            Token::Word(name @ (keyword::REALTIME | keyword::TIME | keyword::SIGNED)) => {
                return self.unsupported(&format!("the type `{}`", self.names.text(name)));
            }
            _ => return Ok(None),
        };
        self.advance();
        if self.is_sign(Sign::OpenBracket) {
            return self.unsupported("a range in front of a name");
        }
        Ok(Some(kind))
    }

    fn parameter(&mut self) -> Checked<Parameter> {
        let name = self.word()?;
        let range = self.range()?;
        self.expect(Sign::Assign)?;
        let value = self.expression()?;
        let mut bounds = Vec::new();
        loop {
            let is_allowed = self.is_word(keyword::FROM);
            if !is_allowed && !self.is_word(keyword::EXCLUDE) {
                return Ok(Parameter { name, range, value, bounds, inner: None });
            }
            self.advance();
            bounds.push(Bound { is_allowed, set: self.bound_set(is_allowed)? });
        }
    }

    fn bound_set(&mut self, is_allowed: bool) -> Checked<BoundSet> {
        if self.is_sign(Sign::OpenList) || self.is_sign(Sign::OpenBrace) {
            self.advance();
            let values = self.list(Self::expression)?;
            self.expect(Sign::CloseBrace)?;
            return Ok(BoundSet::Values(values));
        }
        let start = self.at;
        if self.is_sign(Sign::OpenParen) || self.is_sign(Sign::OpenBracket) {
            let is_included = self.is_sign(Sign::OpenBracket);
            let place = self.place();
            self.advance();
            let low = BoundEnd { value: self.bound_end(true, place)?, is_included };
            if self.accept(Sign::Colon) {
                let value = self.bound_end(false, place)?;
                let is_included = self.is_sign(Sign::CloseBracket);
                if !is_included && !self.is_sign(Sign::CloseParen) {
                    return Err(self.expected("`]` or `)`"));
                }
                self.advance();
                return Ok(BoundSet::Interval { low, high: BoundEnd { value, is_included } });
            }
            if is_allowed || is_included {
                return Err(self.expected("`:`"));
            }
        }
        // `exclude (a + b)` is an expression that begins with a parenthesis.
        self.at = start;
        if is_allowed {
            return Err(self.expected("`[`, `(` or `'{`"));
        }
        Ok(BoundSet::Values(vec![self.expression()?]))
    }

    /// One end of an interval: nothing for an infinite one.
    fn bound_end(&mut self, is_low: bool, place: Place) -> Checked<Option<crate::tree::NodeId>> {
        match self.infinity() {
            Some(is_negative) if is_negative == is_low => Ok(None),
            Some(_) => {
                let message = "an interval goes from a smaller to a larger value";
                Err(Problem::error(code::BAD_CONSTANT, place, message).into())
            }
            None => self.expression().map(Some),
        }
    }
}
