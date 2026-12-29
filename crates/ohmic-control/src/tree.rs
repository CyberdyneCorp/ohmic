//! The structure of a script: commands and the blocks around them.

use crate::lexer::{Line, clean};

/// A command or a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Command(Line),
    /// Conditions with what follows them, then the final `else`.
    If(Vec<(Line, Vec<Node>)>, Vec<Node>),
    While(Line, Vec<Node>),
    /// Runs before the condition is checked the first time.
    DoWhile(Line, Vec<Node>),
    Repeat(Line, Vec<Node>),
    Foreach(Line, Vec<Node>),
    /// `break` and `continue`, which may name how many loops they leave.
    Break(Line),
    Continue(Line),
    /// A place for `goto`. It does nothing itself.
    Label(Line),
}

/// A script, ready to run, with the mistakes in its structure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    pub(crate) nodes: Vec<Node>,
    /// Each mistake is a sentence with the line it is about.
    pub mistakes: Vec<(Line, String)>,
}

impl Script {
    /// Reads the lines between `.control` and `.endc`.
    #[must_use]
    pub fn parse(lines: &[Line]) -> Self {
        let mut parser =
            Parser { lines: clean(lines).into_iter().peekable(), mistakes: Vec::new(), loops: 0 };
        let mut nodes = Vec::new();
        loop {
            nodes.extend(parser.block());
            // A block ends at `end` or `else`, which nothing opened here.
            let Some(line) = parser.lines.next() else { break };
            let message = format!("`{}` belongs to no block", line.keyword());
            parser.mistakes.push((line, message));
        }
        Self { nodes, mistakes: parser.mistakes }
    }
}

/// The names of the ends of blocks. ngspice has all of them for `end`.
const ENDS: [&str; 6] = ["end", "endif", "endwhile", "enddowhile", "endrepeat", "endforeach"];

/// Whether a block ends before this line.
fn is_end(line: &Line) -> bool {
    line.keyword() == "else" || ENDS.contains(&line.keyword())
}

/// Deepest nesting of blocks, which keeps recursion within the stack.
const MAX_DEPTH: usize = 200;

struct Parser {
    lines: std::iter::Peekable<std::vec::IntoIter<Line>>,
    mistakes: Vec<(Line, String)>,
    /// How many blocks are open.
    loops: usize,
}

impl Parser {
    /// The commands up to the `end` or `else` that closes the block.
    fn block(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        while let Some(line) = self.lines.next_if(|line| !is_end(line)) {
            if self.loops == MAX_DEPTH {
                let message = format!("blocks nest more than {MAX_DEPTH} levels deep");
                self.mistakes.push((line, message));
                // Reading on without nesting still finds the ends.
                continue;
            }
            self.loops += 1;
            nodes.push(self.node(line));
            self.loops -= 1;
        }
        nodes
    }

    fn node(&mut self, line: Line) -> Node {
        match line.keyword() {
            "if" => self.conditional(line),
            // A block that always runs.
            "begin" => {
                let body = self.block();
                self.close(&line, |_| Node::If(Vec::new(), body))
            }
            "while" => self.looped(line, Node::While),
            "dowhile" => self.looped(line, Node::DoWhile),
            "repeat" => self.looped(line, Node::Repeat),
            "foreach" => self.looped(line, Node::Foreach),
            "break" => Node::Break(line),
            "continue" => Node::Continue(line),
            "label" => Node::Label(line),
            _ => Node::Command(line),
        }
    }

    fn looped(&mut self, line: Line, kind: fn(Line, Vec<Node>) -> Node) -> Node {
        let mut body = self.block();
        // Only `if` has an `else`; what follows it still belongs to the loop.
        while let Some(stray) = self.lines.next_if(|line| line.keyword() == "else") {
            self.mistakes.push((stray, "this `else` has no `if`".to_owned()));
            body.extend(self.block());
        }
        self.close(&line, |line| kind(line, body))
    }

    fn conditional(&mut self, line: Line) -> Node {
        let mut branches = vec![(line.clone(), self.block())];
        let mut otherwise = Vec::new();
        while let Some(next) = self.lines.next_if(|line| line.keyword() == "else") {
            let rest = next.arguments();
            if rest.starts_with("if") {
                let condition = Line { text: rest.to_owned(), place: next.place.clone() };
                branches.push((condition, self.block()));
                continue;
            }
            if !rest.is_empty() {
                self.mistakes.push((next.clone(), format!("`{rest}` after `else` has no effect")));
            }
            otherwise = self.block();
            break;
        }
        while let Some(stray) = self.lines.next_if(|line| line.keyword() == "else") {
            self.mistakes.push((stray, "this `if` already has an `else`".to_owned()));
            self.block();
        }
        self.close(&line, |_| Node::If(branches, otherwise))
    }

    /// Expects the `end` of a block. Without one it is not known what belongs
    /// to the block, so none of it runs.
    fn close(&mut self, opening: &Line, block: impl FnOnce(Line) -> Node) -> Node {
        if self.lines.next().is_some() {
            return block(opening.clone());
        }
        let message = format!("this `{}` has no `end`, so nothing in it runs", opening.keyword());
        self.mistakes.push((opening.clone(), message));
        Node::If(Vec::new(), Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Place;

    fn parse(text: &str) -> Script {
        let line = |(at, text): (usize, &str)| Line {
            text: text.to_owned(),
            place: Place { file: "t".into(), line: at + 1 },
        };
        Script::parse(&text.lines().enumerate().map(line).collect::<Vec<_>>())
    }

    /// The tree as text, with blocks in braces.
    fn show(nodes: &[Node]) -> String {
        let show = |node: &Node| match node {
            Node::Command(line) | Node::Break(line) | Node::Continue(line) | Node::Label(line) => {
                line.text.clone()
            }
            Node::While(line, body)
            | Node::DoWhile(line, body)
            | Node::Repeat(line, body)
            | Node::Foreach(line, body) => format!("{}{{{}}}", line.text, self::show(body)),
            Node::If(branches, otherwise) => {
                let mut text = String::new();
                for (line, body) in branches {
                    text += &format!("{}{{{}}}", line.text, self::show(body));
                }
                text + &format!("else{{{}}}", self::show(otherwise))
            }
        };
        nodes.iter().map(show).collect::<Vec<_>>().join(";")
    }

    #[test]
    fn blocks_nest() {
        let script = parse("a\nif x\nb\nelse if y\nc\nelse\nwhile z\nbreak\nend\nend\nd");
        assert_eq!(show(&script.nodes), "a;if x{b}if y{c}else{while z{break}};d");
        assert!(script.mistakes.is_empty());
        let script = parse("begin\na\nrepeat 2\nb\nendrepeat\nend\nc");
        assert_eq!(show(&script.nodes), "else{a;repeat 2{b}};c");
        assert!(script.mistakes.is_empty());
    }

    #[test]
    fn mistakes_name_their_line() {
        let places = |text| -> Vec<usize> {
            parse(text).mistakes.iter().map(|(line, _)| line.place.line).collect()
        };
        assert_eq!(places("a\nend\nb"), [2]);
        assert_eq!(places("else\na"), [1]);
        assert_eq!(places("while x\na"), [1]);
        assert_eq!(places("if x\nelse\nelse\nend"), [3]);
        assert_eq!(places("begin\na"), [1]);
        assert_eq!(places(&"repeat\n".repeat(300)).len(), 300);
    }
}
