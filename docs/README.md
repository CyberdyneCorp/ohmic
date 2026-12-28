# Writing documentation

The files here are the source of <https://cyberdynecorp.github.io/ohmic/docs/>, whose first page is [index.md](index.md). They are plain
Markdown and must read well on GitHub too. This file is for writers and is not on the page.

| Folder | Part of the page |
| --- | --- |
| [`tutorial`](tutorial/README.md) | Three courses: Learn SPICE, the SPICE language (`spice-language`), and Verilog-A and Verilog-AMS (`verilog-ams`) |
| [`guide`](guide/README.md) | How Ohmic does things |
| [`library`](library/README.md) | Ohmic inside other programs |
| `performance.md`, `gpu.md`, `ngspice-examples.md`, `plan.md` | The project |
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

A block that starts with ` ```spice deck ` is a whole netlist, with a title and an analysis. On the page it has buttons to run
it, change it, and open it in the simulator. Name the signals worth seeing with `.print`; without it, the page shows all voltages. A
netlist with a `.control` script has no buttons, as only the program runs scripts.

Two tests run every such block: `just test` with the program, where a warning is a failure too, and `just web-test` with the
simulator of the page. A block that starts with ` ```text output ` below the netlist shows lines of what the program prints for it. Every line must be there, and
every error and warning of the run must be among them. A line `= help:` that the program prints below a message belongs below it here, too. So a netlist may fail when the text says how. Use ` ```spice ` for lines that are not a whole netlist.

### Files that a netlist reads

A block that starts with ` ```verilog file=diode.va ` or ` ```spice file=parts.lib ` is a file. A netlist of the same page that names it with `.hdl`, `.include` or
`.lib` reads it, in the tests as on the page, and readers can change it there. A name may occur once on a page.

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
| `<!-- = circuit 1: after -->` | The first netlist of the page, in place of the one above |

Units can have a prefix from `f` to `G`, as in `693 us` or `-2.0 mA`. For anything else, write a `.meas` statement.

## Programs

Code in Rust stands in ` ```rust ` blocks, each a whole program with `main`. The tests of `ohmic-session` run them: add new files of
`docs/library` to the module `documentation` in `crates/ohmic-session/src/lib.rs`. A test fails when one is missing.

Programs in Python stand in ` ```python ` blocks, in `library/other-languages.md` and `guide/server.md`. A test of `ohmic-cli` runs them and compares
what they print with the text behind the block: either `It prints:` and a ` ```text ` block, or `` It prints `...`. `` Those in `library/python.md` and `tutorial/python.md` need the package, so
`just python-test` runs them. It also compares the picture `tutorial/gain.svg`; `UPDATE_DRAWINGS=1 just python-test` draws it again. The web page and the
program for Node in `library/web-pages.md` have tests of their own, `library` in `web/tests`.

Colours exist for `rust`, `sh`, `text`, `json`, `toml`, `python`, `js`, `ts`, `html` and `nginx`. Commands, and programs in any other place or language,
are not tested: run them yourself.

## Pictures

`![A divider: two resistors in series](divider.svg)` shows an SVG file beside the page. The text in brackets describes it
for those who cannot see it. The drawing becomes part of the page, so draw with `currentColor`, which follows the theme. Scripts, styles and
links are not allowed in it, and neither are other kinds of pictures.

The circuits of the tutorial are drawn with the symbols of the schematic editor. Describe a new one in
`web/scripts/docs/drawings/circuits.ts` and run `npm run drawings`, which writes the SVG files. A test compares every drawing with the netlist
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
