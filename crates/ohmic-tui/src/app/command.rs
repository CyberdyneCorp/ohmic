//! Everything the user can ask for, with its key and its place in the help.

use termite::KeySymbol;

/// One thing the user can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Leaves the program.
    Quit,
    /// Shows or hides the help.
    Help,
    /// Opens the command palette.
    Palette,
    /// Reads the netlist again and simulates it.
    Rerun,
    /// Stops the simulation.
    Stop,
    /// Simulates again whenever the file changes.
    AutoRerun,
    /// Switches between dark and light.
    Theme,
    /// Shows the next tab.
    NextTab,
    /// Shows the previous tab.
    PreviousTab,
    /// Shows a tab by its position.
    Tab(usize),
    /// Moves the keyboard between the signal list and the plot.
    Focus,
    /// Shows or hides the signal list.
    Sidebar,
    /// Starts typing a signal filter.
    Filter,
    /// Shows or hides the selected signal.
    Toggle,
    /// Shows or hides a signal by its variable number.
    ToggleSignal(usize),
    /// Shows only the selected signal.
    Solo,
    /// Moves the selected signal to another pane.
    MoveTrace,
    /// Selects the next pane.
    NextPane,
    /// Cycles through magnitude, decibels, phase and so on.
    Component,
    /// Switches to a logarithmic x axis and back.
    LogX,
    /// Shows less of the x axis.
    ZoomIn,
    /// Shows more of the x axis.
    ZoomOut,
    /// Moves towards smaller x.
    PanLeft,
    /// Moves towards larger x.
    PanRight,
    /// Shows less of the y axis.
    ZoomInY,
    /// Shows more of the y axis.
    ZoomOutY,
    /// Shows everything.
    Fit,
    /// Fits the y axis of the selected pane.
    FitY,
    /// Selects or places cursor A.
    CursorA,
    /// Selects or places cursor B.
    CursorB,
    /// Moves the selected cursor left.
    CursorLeft,
    /// Moves the selected cursor right.
    CursorRight,
    /// Moves the selected cursor to the previous sample.
    SampleLeft,
    /// Moves the selected cursor to the next sample.
    SampleRight,
    /// Removes the cursors.
    ClearCursors,
    /// Zooms to the range between the cursors.
    ZoomToCursors,
    /// Switches between the plot and a table of samples.
    Values,
    /// Goes to the next message about the netlist.
    NextMessage,
    /// Goes to the previous message about the netlist.
    PreviousMessage,
    /// Shows the next source file.
    NextSource,
}

/// An action as the help and the palette list it.
#[derive(Debug)]
pub(crate) struct Command {
    /// What it does.
    pub(crate) action: Action,
    /// The key that triggers it.
    pub(crate) key: KeySymbol,
    /// The key as printed.
    pub(crate) label: &'static str,
    /// A short description.
    pub(crate) title: &'static str,
    /// The heading it is listed under.
    pub(crate) group: &'static str,
}

const fn on(
    group: &'static str,
    character: char,
    label: &'static str,
    title: &'static str,
    action: Action,
) -> Command {
    Command { action, key: KeySymbol::Character(character), label, title, group }
}

const RUN: &str = "Simulation";
const VIEW: &str = "Range";
const SIGNALS: &str = "Signals";
const CURSORS: &str = "Cursors";
const GENERAL: &str = "General";

/// Every command, in the order of the help.
pub(crate) const COMMANDS: &[Command] = &[
    on(RUN, 'r', "r", "Run again", Action::Rerun),
    on(RUN, 'x', "x", "Stop the simulation", Action::Stop),
    on(RUN, 'w', "w", "Run on every file change", Action::AutoRerun),
    on(VIEW, '+', "+", "Zoom in", Action::ZoomIn),
    on(VIEW, '-', "-", "Zoom out", Action::ZoomOut),
    Command {
        action: Action::PanLeft,
        key: KeySymbol::Left,
        label: "←",
        title: "Move left",
        group: VIEW,
    },
    Command {
        action: Action::PanRight,
        key: KeySymbol::Right,
        label: "→",
        title: "Move right",
        group: VIEW,
    },
    on(VIEW, '}', "}", "Zoom in vertically", Action::ZoomInY),
    on(VIEW, '{', "{", "Zoom out vertically", Action::ZoomOutY),
    on(VIEW, 'f', "f", "Fit everything", Action::Fit),
    on(VIEW, 'y', "y", "Fit the y axis of the pane", Action::FitY),
    on(VIEW, 'l', "l", "Logarithmic x axis", Action::LogX),
    Command {
        action: Action::Toggle,
        key: KeySymbol::Character(' '),
        label: "Space",
        title: "Show or hide the signal",
        group: SIGNALS,
    },
    on(SIGNALS, 'o', "o", "Show only this signal", Action::Solo),
    on(SIGNALS, 'm', "m", "Move the signal to another pane", Action::MoveTrace),
    on(SIGNALS, 'p', "p", "Next pane", Action::NextPane),
    on(SIGNALS, 'd', "d", "Magnitude, dB, phase of the pane", Action::Component),
    on(SIGNALS, '/', "/", "Filter the signals", Action::Filter),
    on(SIGNALS, 's', "s", "Show or hide the signal list", Action::Sidebar),
    on(CURSORS, 'a', "a", "Cursor A", Action::CursorA),
    on(CURSORS, 'b', "b", "Cursor B", Action::CursorB),
    on(CURSORS, ',', ",", "Move the cursor left", Action::CursorLeft),
    on(CURSORS, '.', ".", "Move the cursor right", Action::CursorRight),
    on(CURSORS, '<', "<", "Previous sample", Action::SampleLeft),
    on(CURSORS, '>', ">", "Next sample", Action::SampleRight),
    on(CURSORS, 'z', "z", "Zoom to the cursors", Action::ZoomToCursors),
    on(CURSORS, 'c', "c", "Remove the cursors", Action::ClearCursors),
    Command {
        action: Action::Focus,
        key: KeySymbol::Tab,
        label: "Tab",
        title: "Signal list or plot",
        group: GENERAL,
    },
    on(GENERAL, ']', "]", "Next tab", Action::NextTab),
    on(GENERAL, '[', "[", "Previous tab", Action::PreviousTab),
    on(GENERAL, 'v', "v", "Plot or table of values", Action::Values),
    on(GENERAL, 'n', "n", "Next netlist message", Action::NextMessage),
    on(GENERAL, 'N', "N", "Previous netlist message", Action::PreviousMessage),
    on(GENERAL, 'i', "i", "Next source file", Action::NextSource),
    on(GENERAL, 't', "t", "Dark or light theme", Action::Theme),
    on(GENERAL, ':', ":", "Find a command or signal", Action::Palette),
    on(GENERAL, '?', "?", "Help", Action::Help),
    on(GENERAL, 'q', "q", "Quit", Action::Quit),
];

/// The action a key triggers, if any.
pub(crate) fn action_for(key: &KeySymbol) -> Option<Action> {
    match key {
        // The same key without Shift on common keyboards.
        KeySymbol::Character('=') => return Some(Action::ZoomIn),
        KeySymbol::Function(1) => return Some(Action::Help),
        KeySymbol::Enter => return Some(Action::Toggle),
        KeySymbol::Character(digit @ '1'..='9') => {
            return Some(Action::Tab(*digit as usize - '1' as usize));
        }
        _ => {}
    }
    COMMANDS.iter().find(|command| command.key == *key).map(|command| command.action)
}

/// Scores how well `query` matches `text`, or `None` when its characters do
/// not all occur in order. Runs and word starts count more; case is ignored.
pub(crate) fn score(query: &str, text: &str) -> Option<i32> {
    let mut total = 0;
    let mut rest = text.chars().flat_map(char::to_lowercase).peekable();
    let mut before = ' ';
    let mut adjacent = false;
    for wanted in query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase) {
        loop {
            let found = rest.next()?;
            let starts_word = !before.is_alphanumeric();
            before = found;
            if found == wanted {
                total += 1 + 4 * i32::from(adjacent) + 3 * i32::from(starts_word);
                adjacent = true;
                break;
            }
            adjacent = false;
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_commands_share_a_key_or_an_action() {
        for (index, command) in COMMANDS.iter().enumerate() {
            for other in &COMMANDS[index + 1..] {
                assert_ne!(command.key, other.key, "{}", command.title);
                assert_ne!(command.action, other.action, "{}", command.title);
            }
            assert_eq!(action_for(&command.key), Some(command.action));
        }
    }

    #[test]
    fn matching_prefers_words_and_runs() {
        assert_eq!(score("xyz", "Zoom in"), None);
        assert_eq!(score("nz", "Zoom in"), None);
        assert!(score("", "Zoom in").is_some());
        assert!(score("zi", "Zoom in") > score("zi", "Resize it"));
        assert!(score("OUT", "v(out)") > score("out", "v(o_u_t)"));
    }
}
