//! Commands about whole circuits: `setcirc`, `remcirc`, `mc_source`, `circbyline`.

use std::fmt::Write as _;

use super::{Done, Flow, Interpreter};
use crate::tree::Script;

impl Interpreter<'_> {
    pub(super) fn circuit_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "setcirc" => self.choose_circuit(text),
            "remcirc" => self.simulator.remove_circuit().map(|()| self.take_constants()),
            "mc_source" => self.simulator.copy_circuit().map(|()| self.take_constants()),
            "optran" => {
                self.warn(
                    "`optran` has no effect: when no operating point is found, \
                     a transient analysis of its own looks for one",
                );
                Ok(())
            }
            _ => return None,
        })
    }

    /// `setcirc` lists the circuits, `setcirc 2` chooses one.
    fn choose_circuit(&mut self, text: &str) -> Done {
        let (titles, current) = self.simulator.circuits();
        if text.is_empty() {
            let mut list = "List of circuits loaded:\n".to_owned();
            for (at, title) in titles.iter().enumerate() {
                let mark = if at == current { "Current" } else { "" };
                let _ = writeln!(list, "{mark}\t{}\t{title}", at + 1);
            }
            self.print(&list);
            return Ok(());
        }
        let number = text.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
        let index = number.ok_or_else(|| format!("`{text}` is not the number of a circuit"))?;
        self.simulator.choose_circuit(index)?;
        self.take_constants();
        Ok(())
    }

    /// `circbyline text`: one line of a new circuit, which `.end` completes.
    pub(super) fn type_circuit(&mut self, text: &str) -> Result<Flow, String> {
        self.typed.push_str(text);
        self.typed.push('\n');
        if !text.eq_ignore_ascii_case(".end") {
            return Ok(Flow::Next);
        }
        let netlist = std::mem::take(&mut self.typed);
        self.check_depth()?;
        let path = self.path("circbyline");
        let lines = self.simulator.load_text(&path, netlist)?;
        self.take_constants();
        Ok(self.nested(&Script::parse(&lines)))
    }
}
