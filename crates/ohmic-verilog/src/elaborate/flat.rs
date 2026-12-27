//! Writes the collected analog half as one module, and has it compiled.

use std::collections::BTreeMap;
use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{Models, Place, compile_tokens};

use super::Elaborator;
use super::analog::Half;

impl Elaborator<'_> {
    /// Compiles the analog half, if the module has one.
    pub(super) fn finish_half(&mut self, name: &str, place: Place) {
        if !self.half.is_used {
            return;
        }
        let half = std::mem::take(&mut self.half);
        let border = half.border.clone();
        self.design.terminals = half.terminals.len();
        let tokens = self.flat_module(half, name, place);
        let limits = self.around.models;
        match compile_tokens(&tokens, &border, limits, self.around.sources.clone()) {
            Ok(mut library) => {
                std::mem::take(&mut library.warnings).into_iter().for_each(|w| self.report(w));
                self.design.models = Some(Arc::new(Models::new(library, limits)));
            }
            Err(failure) => failure.problems.into_iter().for_each(|problem| self.report(problem)),
        }
    }

    fn flat_module(&self, half: Half, name: &str, place: Place) -> Vec<Token> {
        let Half { head, code, renamed, terminals, nodes, .. } = half;
        let token = |kind: Kind| Token { kind, place };
        let word = |text: &str| token(Kind::Word(text.into()));
        let names = |between: &'static str| {
            let mut list = Vec::new();
            for terminal in &terminals {
                if !list.is_empty() {
                    list.push(token(Kind::Sign(between)));
                }
                list.push(token(Kind::Word(terminal.clone())));
            }
            list
        };
        let mut out = self.around.disciplines.to_vec();
        out.extend([word("module"), word(name), token(Kind::Sign("("))]);
        out.extend(names(","));
        out.extend([token(Kind::Sign(")")), token(Kind::Sign(";"))]);
        if !terminals.is_empty() {
            out.push(word("inout"));
            out.extend(names(","));
            out.push(token(Kind::Sign(";")));
        }
        let nodes = nodes.into_iter().filter(|(name, _)| !renamed.contains_key(name));
        let nodes: BTreeMap<Arc<str>, [Token; 3]> = nodes.collect();
        out.extend(nodes.into_values().flatten());
        let rename = |mut token: Token| {
            if let Kind::Word(text) = &mut token.kind
                && let Some(same) = renamed.get(text)
            {
                *text = same.clone();
            }
            token
        };
        out.extend(head.into_iter().chain(code).map(rename));
        out.extend([word("endmodule"), token(Kind::End)]);
        if std::env::var("AMS").is_ok() { for t in &out { eprint!("{:?} ", t.kind); } }
        out
    }
}
