//! Files that a module opens. Icarus Verilog 12 gives the same texts and files, except for the
//! comment that it puts at the start of memory files.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::collections::BTreeMap;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Library, Limits, Machine, Notice};
use ohmic_veriloga::{IncludedFile, Options, SourceFiles};

/// What a module can read.
#[derive(Debug)]
struct Given;

impl SourceFiles for Given {
    fn read(&self, path: &str, _from: &str) -> Result<Option<IncludedFile>, String> {
        let text = match path {
            "in.txt" => "a b 12 zz\n0x1f 1.5 abc\nlast",
            _ => return Ok(None),
        };
        Ok(Some(IncludedFile { name: path.into(), text: text.into() }))
    }
}

/// The texts of a module and the files that it writes. Every step is taken twice.
fn run(items: &str) -> (Vec<String>, BTreeMap<String, String>) {
    let text = format!("module m;\n{items}\nendmodule");
    let library = Library::parse("m.v", &text, &Given, &Options::default()).unwrap();
    let built = library.build("m", &[], &Given, Limits::default(), &CancelToken::default());
    let (design, _) = built.unwrap_or_else(|problems| {
        panic!("{}", problems.iter().map(|p| p.render(&library.sources)).collect::<String>())
    });
    let mut machine = Machine::new(Arc::new(design));
    machine.start(&[]);
    let (mut lines, mut files) = (Vec::new(), BTreeMap::new());
    loop {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(text) | Notice::Warning(text) | Notice::Failure(text) => {
                    lines.push(text)
                }
                Notice::File(part) => {
                    let file: &mut String = files.entry(part.name.to_string()).or_default();
                    if part.is_first {
                        file.clear();
                    }
                    file.push_str(&part.text);
                }
                Notice::Finish => {}
                Notice::Fault(message, _) => panic!("{message}"),
            }
        }
        let Some(tick) = machine.next() else { return (lines, files) };
        machine.run(tick, &[]);
        machine.rollback();
        machine.run(tick, &[]);
        machine.commit();
    }
}

#[test]
fn files_are_written_with_both_kinds_of_numbers() {
    let (lines, files) = run("integer f, g, h; reg [3:0] a = 0; reg [7:0] m [0:4]; integer i;
        initial begin
            f = $fopen(\"f.txt\"); g = $fopen(\"g.txt\"); h = $fopen(\"h.txt\", \"w\");
            $display(\"%h %h %h\", f, g, h);
            $fdisplay(f | g | 1, \"all %0d\", 3);
            $fwrite(h, \"no end\"); $fwriteh(h, 8'd200); $fdisplayb(h, a);
            $fmonitor(g, \"%0d %0d\", $time, a);
            $fstrobe(h, \"%0d\", a); a = 1;
            #1 a = 2; #1 $fclose(f); $fflush(g); $fflush; a = 3;
            f = $fopen(\"again.txt\"); $display(\"%h\", f);
            h = $fopen(\"h.txt\", \"w\"); $fdisplay(h, \"new\");
            #1 $fdisplay(4, \"by number\"); $fdisplay(16, \"lost\"); $fdisplay(16, \"too\");
            for (i = 0; i < 5; i = i + 1) m[i] = i * 17;
            m[3] = 8'hxz; $writememh(\"m.hex\", m); $writememb(\"m.bin\", m, 3, 1);
        end");
    assert_eq!(lines[..3], ["00000002 00000004 80000003", "all 3", "00000002"]);
    assert_eq!(lines.len(), 4);
    assert!(lines[3].contains("0x10"), "{}", lines[3]);
    let file = |name: &str| files[name].as_str();
    assert_eq!(file("f.txt"), "all 3\n");
    assert_eq!(file("g.txt"), "all 3\n0 1\n1 2\n2 3\nby number\n");
    assert_eq!(file("h.txt"), "new\n");
    assert_eq!(file("m.hex"), "00\n11\n22\nxz\n44\n");
    assert_eq!(file("m.bin"), "xxxxzzzz\n00100010\n00010001\n");
    assert_eq!(files.len(), 6);
}

#[test]
fn files_are_read() {
    let (lines, _) = run("integer f, v, i; reg [79:0] s; real x;
        initial begin
            f = $fopen(\"in.txt\", \"r\");
            v = $fgetc(f); $display(\"%c %0d\", v, $ftell(f));
            v = $ungetc(8'h71, f); v = $fgets(s, f); $display(\"[%0s] %0d\", s, v);
            #1 v = $fscanf(f, \"0x%h %f %s\", i, x, s);
            $display(\"%0d %0d %g [%0s] %0d\", v, i, x, s, $feof(f));
            v = $fgets(s, f); $display(\"%0d\", v);
            v = $fgets(s, f); $display(\"[%0s] %0d %0d\", s, v, $feof(f));
            v = $fgets(s, f); $display(\"%0d %0d\", v, $feof(f));
            v = $fgetc(f); $display(\"%0d %0d\", v, $fscanf(f, \"%d\", i));
            #1 v = $fseek(f, 2, 0); v = $fgetc(f); $display(\"%c\", v);
            v = $fseek(f, -1, 2); v = $fgetc(f); $display(\"%c\", v);
            v = $rewind(f); v = $fgetc(f); $display(\"%c %0d\", v, $ftell(f));
            v = $ferror(f, s); $display(\"%0d [%0s]\", v, s);
            $fclose(f); $display(\"%0d %0d\", $feof(f), $fopen(\"none.txt\", \"r\"));
        end");
    assert_eq!(
        lines,
        [
            "a 1",
            "[q b 12 zz\n] 10",
            "3 31 1.5 [abc] 0",
            "1",
            "[last] 4 1",
            "0 1",
            "-1 -1",
            "b",
            "t",
            "a 1",
            "0 []",
            "-1 0"
        ]
    );
}
