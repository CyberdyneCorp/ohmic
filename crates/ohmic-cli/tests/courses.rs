//! The commands in the courses about boards and chips print what the text says.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(folder: &Path, line: &str) -> String {
    let words = line.split_whitespace().skip(1);
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.current_dir(folder).args(words).output().unwrap();
    let code = output.status.code().unwrap();
    let messages = String::from_utf8_lossy(&output.stderr);
    // 3 is a limit that is missed, which a lesson may want.
    assert!(code == 0 || code == 3, "`{line}` ends with {code}: {messages}");
    String::from_utf8(output.stdout).unwrap()
}

/// Runs the commands of a lesson in a folder of its own. Every block `file=` is a file there, and so is a netlist
/// with the comment `<!-- saved as NAME -->` below it. If they print something and the next block is `text`, it
/// has to be all of that. Gives the number of these blocks.
fn check_lesson(lesson: &str, drawings: &[&str]) -> usize {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(lesson.replace('/', "_"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for name in drawings {
        let drawing = root().join("examples/schematics").join(name);
        std::fs::copy(drawing, folder.join(name)).unwrap();
    }
    let text = std::fs::read_to_string(root().join("docs/tutorial").join(lesson)).unwrap();
    let (mut printed, mut deck, mut shown) = (None, String::new(), 0);
    // Every second part is a block of code.
    for (index, part) in text.split("\n```").enumerate() {
        let (first, content) = part.split_once('\n').unwrap_or_default();
        if index % 2 == 0 {
            if let Some((_, rest)) = part.split_once("<!-- saved as ") {
                std::fs::write(folder.join(rest.split_once(" -->").unwrap().0), &deck).unwrap();
            }
        } else if let Some((_, name)) = first.split_once(" file=") {
            std::fs::write(folder.join(name), format!("{content}\n")).unwrap();
        } else if first == "spice deck" {
            deck = format!("{content}\n");
        } else if first == "sh" {
            let own = content.lines().filter(|line| line.starts_with("ohmic "));
            let output: String = own.map(|line| run(&folder, line)).collect();
            printed = Some(output).filter(|output| !output.is_empty());
        } else if let (Some(printed), "text") = (printed.take(), first) {
            assert_eq!(printed, format!("{content}\n"), "{lesson}");
            shown += 1;
        }
    }
    shown
}

#[test]
fn a_drawing_of_a_board_gives_the_netlist_and_the_results_of_its_lesson() {
    let name = |ending| format!("kicad_regulator.{ending}");
    let (drawing, project, models) = (name("kicad_sch"), name("kicad_pro"), name("lib"));
    let lesson = "boards/drawing.md";
    assert_eq!(check_lesson(lesson, &[&drawing, &project, &models]), 1);

    let examples = root().join("examples/schematics");
    let text = std::fs::read_to_string(root().join("docs/tutorial").join(lesson)).unwrap();
    let netlist = std::fs::read_to_string(examples.join(name("cir"))).unwrap();
    assert_eq!(run(&examples, &format!("ohmic netlist {drawing}")), netlist);
    assert!(text.contains(&format!("```spice deck\n{netlist}```")));
    let models = std::fs::read_to_string(examples.join(models)).unwrap();
    assert!(text.contains(&format!("```spice file=kicad_regulator.lib\n{models}```")));
}

#[test]
fn the_specifications_for_the_board_give_the_results_of_their_lessons() {
    assert_eq!(check_lesson("boards/limits.md", &[]), 5);
    assert_eq!(check_lesson("boards/parts-search.md", &[]), 4);
}

/// The regulator in every lesson about it has the parts of the drawing, and only the values that a lesson has changed.
#[test]
fn the_lessons_about_the_board_use_the_same_models() {
    let models =
        std::fs::read_to_string(root().join("examples/schematics/kicad_regulator.lib")).unwrap();
    let models = &models[models.find("* VR25").unwrap()..];
    for lesson in ["vendor-parts", "loop-gain", "limits", "parts-search", "chip-and-trace"] {
        let text =
            std::fs::read_to_string(root().join(format!("docs/tutorial/boards/{lesson}.md")))
                .unwrap();
        assert!(text.contains(&format!("```spice file=regulator.lib\n{models}```")), "{lesson}");
    }
}

#[test]
fn corners_and_tables_of_the_chip_are_those_of_their_lessons() {
    assert_eq!(check_lesson("chips/corners.md", &[]), 1);
    assert_eq!(check_lesson("chips/cells.md", &[]), 1);

    // The lesson shows a part of the Liberty file, without its indentation.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("chips_cells.md");
    let library = std::fs::read_to_string(folder.join("typical.lib")).unwrap();
    let text = std::fs::read_to_string(root().join("docs/tutorial/chips/cells.md")).unwrap();
    let start = text.find("```text\ncell_rise").unwrap() + "```text\n".len();
    let table = text[start..].split("\n```").next().unwrap();
    let plain = |text: &str| text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    assert!(plain(&library).contains(&plain(table)), "{table}");
}

/// The process of the lessons about chips is the same in each.
#[test]
fn the_lessons_about_the_chip_use_the_same_process() {
    let processes = ["open-pdk", "corners", "wires", "cells", "speed"].map(|lesson| {
        let path = root().join(format!("docs/tutorial/chips/{lesson}.md"));
        let text = std::fs::read_to_string(path).unwrap();
        let (_, rest) = text.split_once("```spice file=process.lib\n").unwrap();
        rest.split_once("\n```").unwrap().0.to_owned()
    });
    assert!(processes.iter().all(|process| *process == processes[0]));
}
