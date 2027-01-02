# Writing documentation

The files here are the source of <https://cyberdynecorp.github.io/ohmic/docs/>, whose first page is [index.md](index.md). They are plain
Markdown and must read well on GitHub too. This file is for writers and is not on the page.

| Folder | Part of the page |
| --- | --- |
| [`tutorial`](tutorial/README.md) | Five courses: Learn SPICE, the SPICE language (`spice-language`), Verilog-A and Verilog-AMS (`verilog-ams`), a board (`boards`) and a chip (`chips`) |
| [`guide`](guide/README.md) | How Ohmic does things |
| [`library`](library/README.md) | Ohmic inside other programs |
| `performance.md`, `gpu.md`, `ngspice-examples.md`, `ngspice-manual.md`, `plan.md` | The project |
| [`research`](research/README.md) | Notes of the developers, only on GitHub |

The part "Reference" has no files here. `web/scripts/docs/reference.ts` makes it from `web/src/editor/reference`, which the
netlist editor uses as well. The list of crates comes from their `Cargo.toml`.

## Adding a page

1. Write `docs/tutorial/filters.md`. Its first line is the title, `# Filters`, and its first paragraph says what it is about: search
   engines show it.
2. Name it in a list of the `README.md` of its folder, with the link first:
   `2. [Filters](filters.md): what a capacitor does to a sine`. The lists give the order in the navigation, and the text of the link
   the name there. In the `README.md` of the tutorial, each heading with a list is a course with its own part of the navigation. The
   pages of a course may stand in a folder, as `[Models](spice-language/models.md)`.
3. Run `npm run dev` in `web` and open `http://localhost:5173/ohmic/docs/`. The page follows every change of the text.
   `npm run wasm` is needed once before, for the button **Run**.

The build fails when a link leads nowhere, a page is not in the list of its folder, or a file has something that the page cannot show.

## Links

- To other pages: relative, with the file name, such as `../guide/netlist.md#elements`. Anchors are those of GitHub.
- To the reference, the API or the simulator, which have no Markdown: the full address, such as
  `https://cyberdynecorp.github.io/ohmic/docs/reference/elements/#diode` or
  `https://cyberdynecorp.github.io/ohmic/api/ohmic_session/struct.Session.html`.
- To any other file of the repository: relative. The page leads to GitHub.

## Circuits that run

In the tutorial, a netlist also runs by itself once when it comes into view, unless the browser saves data. After 3 s
the page ends such a run and leaves it to the button. If a drawing of the same circuit stands above it, the drawing shows its voltages and moving charges.

A block that starts with ` ```spice deck ` is a whole netlist, with a title and an analysis. On the page it has buttons to run
it, change it, and open it in the simulator. Name the signals worth seeing with `.print`; without it, the page shows all voltages. A
netlist with a `.control` script has no buttons, as only the program runs scripts.

Two tests run every such block: `just test` with the program, where a warning is a failure too, and `just web-test` with the
simulator of the page. A block that starts with ` ```text output ` below the netlist shows lines of what the program prints for it. Every line must be there, and
every error and warning of the run must be among them. A line `= help:` that the program prints below a message belongs below it here, too. So a netlist may fail when the text says how. Use ` ```spice ` for lines that are not a whole netlist.

### Files that a netlist reads

A block that starts with ` ```verilog file=diode.va ` or ` ```spice file=parts.lib ` is a file. A netlist of the same page that names it with `.hdl`, `.include` or
`.lib` reads it, in the tests as on the page, and readers can change it there. A name may occur once on a page.

On the page about [specifications](guide/specifications.md), ` ```text file=name.spec ` is a specification, and ` ```text ` below it is all that `ohmic verify` prints for it.
`just test` compares them.

On the pages about [characterizing cells](guide/characterization.md), [finding values](guide/optimization.md) and [failing parts](guide/what-if.md), `just test` runs the commands `ohmic ...` of each ` ```sh ` block. The ` ```text ` block below it is all that they print.

## Commands

The courses about boards and chips have commands in ` ```sh ` blocks. A test in `crates/ohmic-cli/tests/courses.rs` runs those that begin with `ohmic `, in a folder with the blocks
`file=` of the page. A netlist with `<!-- saved as loop.cir -->` below it is there as well. If they print something and the next block is ` ```text `, it has to be all of that. Add every new lesson
with such blocks to this test.

For all pages of `tutorial`, `guide` and `library`, and the [front page of the repository](../README.md), `crates/ohmic-cli/tests/commands.rs` checks that every command and option of `ohmic`, code of a message, file of the repository and
task of `just` that they name exists, and that the guide names every option. It also runs the commands in the blocks of `guide`, `library` and the front page, beside a copy of `examples` and the files of the page, if their files are there.
It does not run what waits or needs more than a terminal without a user, such as `ohmic tui` and `ohmic serve`. It looks at the exit code only, not at what a command prints.

## Numbers

Every number that a circuit gives must come from a run. Put a comment right behind it, which readers do not see. The number belongs to the
netlist above it:

```text
After 1 ms the voltage is 3.16 V<!-- = after -->.
```

`just web-test` compares the digits that you wrote with the result:

| Comment | Compared with |
| --- | --- |
| `<!-- = after -->` | The measurement `after` of a `.meas` statement |
| `<!-- = op v(out) -->` | A value of a table with one row: `op`, `tf`, `sens`, `pz`, `pssinfo` |
| `<!-- = thd v(out) -->` | The distortion that `.four` finds, as in `4.8 %` |
| `<!-- = after point 2 -->` | Any of these at another point of a `.step` sweep. The first is point 0 |

The text often asks the reader to change something. The comment can do the same:

| Comment | The number comes from |
| --- | --- |
| `<!-- = after with R1 in out 2k -->` | The netlist with this line in place of the one that starts with the same word. ` ; ` separates several lines |
| `<!-- = after without C2 -->` | The netlist without this line |
| `<!-- = tenth adding .meas ac tenth when vdb(out)=-20 -->` | The netlist with one more line |
| `<!-- = after in counter.v: q + 1 -> q + 2 -->` | The file `counter.v` with other text, where the old text stands exactly once |
| `<!-- = circuit 1: after -->` | The first netlist of the page, in place of the one above |

` and ` joins several of these. `size of ` before a name leaves out the sign.

Units can have a prefix from `f` to `G`, as in `693 us` or `-2.0 mA`. For anything else, write a `.meas` statement.

## Steps, sliders and questions

The page of a lesson makes a button of every comment that changes a netlist: it makes the change, shows the lines that differ,
runs the netlist, and can be undone. So the number that a test compares and what the reader sees come from the same comment. Three more
kinds of comments are for the page. GitHub does not show them, so the text must be complete without them.

| Comment | On the page |
| --- | --- |
| `<!-- try: circuit 1: with C1 out 0 10u -->` | A button below the paragraph or list item, for a change without a number in the text |
| `<!-- try to fail: without R2 -->` | The same, for a change that gives an error on purpose |
| `<!-- slide: R2 out 0 [100 to 10k] -->` | A slider for a value of a part, below the netlist above |
| `<!-- slide Amplitude in V: V1 in 0 sin(0 [1 to 5 step 0.5] ?) -->` | A slider for any other value, with a name. `?` stands for any value |
| `<!-- ask v(out) in V within 2 %: op v(out) with R2 out 0 2k -->` | A field for the answer to a question, which the simulation checks |
| `<!-- ask C1 in F within 10 %: ripple is 0.5V with C1 out 0 [3300u] -->` | The same, where the reader looks for a value that gives a result. The one in brackets fits |
| `<!-- ask Time in s within 5 %: 0.78 -->` | The same, for an answer that no simulation gives |

A slider goes in even steps of the logarithm when its range is wide, and in even steps otherwise. The circuit must run
at both ends of the range. `just web-test` runs every change, both ends of every slider, and every question.

Give a lesson only what helps to understand it: a value whose effect is worth seeing, and a question whose answer is one number.

## Programs

Code in Rust stands in ` ```rust ` blocks, each a whole program with `main`. The tests of `ohmic-session` run them: add new files of
`docs/library` to the module `documentation` in `crates/ohmic-session/src/lib.rs`. A test fails when one is missing.

Programs in Python stand in ` ```python ` blocks, in `library/other-languages.md` and `guide/server.md`. A test of `ohmic-cli` runs them and compares
what they print with the text behind the block: either `It prints:` and a ` ```text ` block, or `` It prints `...`. `` Those in `library/python.md` and `tutorial/python.md` need the package, so
`just python-test` runs them. It also compares the picture `tutorial/gain.svg`; `UPDATE_DRAWINGS=1 just python-test` draws it again. The web page and the
program for Node in `library/web-pages.md` have tests of their own, `library` in `web/tests`.

The program in Swift on that page is `crates/ohmic-capi/apple/main.swift`, which only the job `apple` of CI compiles.

Programs in C and C++ stand in ` ```c ` and ` ```cpp ` blocks of `library/c.md`. They are the files in `crates/ohmic-capi/examples`. A test of that crate compares the two, compiles the files and
checks what they print. It does the same with the one program in `tutorial/python.md`.

Programs in Go stand in ` ```go ` blocks of `library/go.md` and `tutorial/python.md`. They are the files in `go/examples`, and `just go-test` compares the two and runs them.

Colours exist for `rust`, `c`, `cpp`, `go`, `cmake`, `sh`, `text`, `json`, `toml`, `python`, `js`, `ts`, `html` and `nginx`. Commands of other programs, and programs in any other place or language,
are not tested: run them yourself.

## Pictures

`![A divider: two resistors in series](divider.svg)` shows an SVG file beside the page. The text in brackets describes it
for those who cannot see it. The drawing becomes part of the page, so draw with `currentColor`, which follows the theme. Scripts, styles and
links are not allowed in it, and neither are other kinds of pictures.

The circuits of the tutorial are drawn with the symbols of the schematic editor. Describe a new one in
`web/src/docs/drawings/circuits.ts` and run `npm run drawings`, which writes the SVG files. A test compares every drawing with the netlist
that follows it in the text: parts, values and connections.

HTML in Markdown is not allowed, except comments and an answer that opens on demand:

```text
<details>
<summary>Answer</summary>

Markdown, with empty lines around it.

</details>
```

## Style

Plain English and short sentences. Explain a term where it first appears. Say what does not work. Write your own text and circuits.
