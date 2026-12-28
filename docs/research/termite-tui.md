# Termite as the base of the simulator TUI

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source audited: `<ref>/termite` at `5e58a69` (version 1.1.0 in development, last release 1.0.0 on 2026-12-23).
Paths below are relative to that repository; `T/` means `crates/termite/src/`, `R/` means `crates/termite-render/src/`.
Status words: **implemented**, **partial**, **stub**, **absent**. "Probe" means the throwaway crate described in section 4.

## 1. Verdict

Termite is a sound base. Everything around the waveform (layout, tables, trees, editor, palette, themes, workers, tests, browser) is implemented.
The built-in chart is good for a few thousand points and general dashboards. It is not a waveform viewer: it scans every sample on each repaint, has no decimation, and its interactive mode ignores log and right-hand axes.

Recommended route: write our own `WaveView` on Termite's public `CustomWidget` contract, keep samples and a min/max pyramid in the simulator, and use built-in widgets for the rest. Send small generic fixes upstream.

## 2. Package facts

| Item | Value | Evidence |
| --- | --- | --- |
| crates.io name | `termite-tui`, imported as `termite`; renderer is `termite-render` | `crates/termite/Cargo.toml:2,15`, `crates/termite-render/Cargo.toml:2` |
| Name trap | crates.io `termite` is an unrelated crate (0.1.0-alpha) | crates.io sparse index, read during this audit |
| Published version | 1.0.0, not yanked; tree is 1.1.0 | sparse index; `crates/termite/Cargo.toml:3` |
| MSRV, edition | 1.88, edition 2024 | `Cargo.toml:18-19` |
| Licence | MIT OR Apache-2.0 | `Cargo.toml:20` |
| Stability | SemVer from 1.0; widget contract has its own `CONTRACT_VERSION = 3` | `docs/stability.md:8`, `T/widget_api/mod.rs` |
| Terminal backends | Crossterm default; Termina, Termion, Termwiz optional (Unix) | `T/viewport.rs:16-27`, `crates/termite/Cargo.toml:23-25` |
| Features | `syntax`, `tokio`, `futures`, `web`, `browser`, `devtools`, `backend-*`; no default features | `crates/termite/Cargo.toml:22-60` |
| Ratatui | none in any release profile; optional adapter is a separate workspace | `Cargo.toml` `exclude`, `crates/termite-ratatui-compat` |
| `unsafe` / lint table | no `[workspace.lints]` and no `forbid(unsafe_code)` found; `deny(missing_docs)` is set | grep over manifests and `lib.rs`; `T/lib.rs:90` |

## 3. Feature inventory

### 3.1 Charts and canvas

| Need | Status | API and evidence |
| --- | --- | --- |
| Line, scatter, bar, area | implemented | `ChartDatasetKind`, `T/chart_presentation.rs:214`; `f64` points `:265` |
| Candlestick, box plot, pie, histogram, grouped/stacked bars, heatmap | implemented | `T/chart_presentation/*.rs`, `T/chart_bars.rs`, `T/heatmap.rs` |
| Legacy integer `Chart` | implemented, not useful here | `i64` points, `T/chart.rs:130` |
| Subcell markers: half block, quadrant, sextant, braille, octant | implemented | `MarkerMode`, `T/raster.rs:67-86` |
| Log axes, base 10 and 2 | implemented for static charts | `ChartScale`, `T/chart_axes.rs:19-29`; samples <= 0 are skipped and split the line `:700-707` |
| dB axis | absent | convert in the simulator, plot linear |
| SI tick labels | implemented n to E only | `T/chart_axes.rs:186`; prefixes start at `n`, so pico and femto values show as fractions of n |
| Minor ticks, titles, explicit ticks | implemented | `ChartTicks`, `T/chart_axes.rs:220` |
| Grid lines | absent as an option | can be faked with `ChartAnnotation` |
| Second Y axis | implemented, one only | `with_y2`, `T/chart_presentation.rs:465` |
| Reference lines, bands, labels | implemented | `ChartAnnotation`, `T/chart_axes.rs:339` |
| Legend | implemented, display only | `T/chart_presentation.rs:393`; no toggle on click |
| Crosshair and tooltip | partial | one cursor, snaps to the nearest sample; `T/chart_interaction.rs:237`; no delta cursor or interpolation |
| Zoom and pan | partial | wheel, drag, box select, keys; linear arithmetic only; Y zoom does not touch `y2` (`apply_view`) |
| Linked X axes | possible in app code | forward `ChartView` events with `Session::set_chart_view`, `T/chart_interaction.rs:1133` |
| Live appended data | implemented, but cannot be interactive | `ChartLive`; `InteractiveChart::valid` rejects a live policy, `T/chart_interaction.rs:289-291` |
| Decimation | absent | `docs/benchmarks.md` lists it as an open cost |
| NaN or infinity as a gap | absent | one non-finite sample makes the whole chart invalid; probe printed `valid(): false` |
| Free drawing (points, lines, rectangles, circles, braille dots) | implemented | `Drawing`, `MarkerBatch`, `T/drawing.rs:29-160` |
| Sparkline, gauges, big digits | implemented | `R/sparkline.rs`, `T/progress_bar.rs`, `R/big_text.rs` |
| Smith, polar, eye diagram, digital bus lanes | absent | can be drawn on `CustomWidget` |

### 3.2 Pixel graphics

| Item | Status | Evidence |
| --- | --- | --- |
| Kitty, iTerm2, Sixel, browser, cell fallback | implemented | `ImageProtocol`, `T/image.rs:37-57`; forced with `TERMITE_IMAGE_PROTOCOL` |
| Detection | from environment variables only; tmux and screen always use cells | `T/image.rs:86-135` |
| Images from memory | implemented | `Image::from_rgba`, `T/image.rs:287`; max 16 M pixels |
| Resend only when changed | implemented | `Signature`, `ProtocolImages::show` in `T/image.rs` |
| Kitty compression | absent | raw RGBA `f=32`; probe: 4,926,045 bytes for a 1280x720 frame |
| Sixel palette | fixed 216-colour cube | `sixel_sequence`, `T/image.rs:807` |
| Overlap | any paint over the image drops it to the cell fallback | `ImagePlacement::unobstructed`, `T/image.rs:728`; cursors must be drawn into the image |
| Images in custom or immediate widgets | cells only | `docs/immediate-mode.md:168`; a pixel plot needs `Node::image` |
| Checked in real Kitty/iTerm2 | not recorded | `openspec/roadmap.md`, H track, "Real terminals" |

### 3.3 Application parts

| Need | Status | API and evidence |
| --- | --- | --- |
| Layout: rows, columns, grid, dock, layers, scroll | implemented | `T/layout.rs`, `T/scroll.rs` |
| Resizable split panes, state readable and restorable | implemented | `T/split.rs:204`, `split_state:870`, `set_split_sizes:898` |
| Tabs, collapsible panes, maximise | implemented | `T/panes.rs`, `T/maximize.rs` |
| Immediate mode | implemented | `ImmediateTerminal`, `T/immediate/terminal.rs:76` |
| Table: sort, pinned rows and columns, selection, styled cells | implemented | `T/table.rs:345-776`; author's benchmark: 100,000 rows, 1.1 ms on an M2 |
| Tree, with lazy directories | implemented | `T/tree.rs:30,133` |
| Text editor: undo, selection, line numbers, wrap, bracket match, completion, validation | implemented | `Editor`, `T/editor.rs:146-207` |
| Editor diagnostics (squiggles, gutter marks), find and replace, multiple cursors | absent as public API | no such method in `T/editor.rs` |
| Editor document size | limited | undo stores full text per snapshot (`T/editor.rs:51`); scroll offset is `u16` (`T/widget.rs`), so about 65,000 lines |
| Syntax highlighting | implemented through Tree-sitter, SPICE absent | packaged grammars `T/syntax_queries/`; own grammar via `register_syntax_grammar`, `T/syntax_profile.rs:1017`; whole text is reparsed after a change (`parser.parse(&source, None)`) |
| Highlighting without a grammar | logs only | `LogHighlightRule`, `T/syntax.rs`; editor accepts only Rust and JSON lexers or a profile |
| Command palette with fuzzy search | implemented | `T/palette.rs`, `T/system_commands.rs` |
| Key bindings, scopes, remapping, help panel | implemented | `T/shortcuts.rs:50,693,727` |
| Mouse: down, up, drag, move, wheel, capture | implemented | `PointerKind`, `T/input.rs:316`; cell precision only |
| Themes: 6 built in, custom palettes, CSS-like stylesheets | implemented | `T/theme.rs:132,559`, `T/stylesheet.rs` |
| `NO_COLOR`, colour depth | implemented | `T/color_policy.rs` |
| Log view, notifications, dialogs, Markdown | implemented | `T/log_view.rs`, `T/notification.rs`, `T/overlay.rs`, `T/markdown.rs` |
| Inline (non-fullscreen) viewport | implemented | `T/viewport.rs` |

### 3.4 Async, tests, web, accessibility

| Need | Status | Evidence |
| --- | --- | --- |
| Worker threads with cancel and progress | implemented; result is `u64` or an error string, so waveforms go through a channel | `T/lib.rs:1223,1257` |
| Wake the UI from another thread | implemented | `Waker`, `T/event_loop.rs:235-265` |
| Tokio | optional | `T/tokio_session.rs` |
| Headless session, input pilot, clock control | implemented | `T/testing/pilot.rs` |
| Cell snapshots with diff and HTML report | implemented | `assert_snapshot!`, `T/testing/mod.rs:406`; `docs/testing.md` |
| SVG frame export | implemented | `T/authoring.rs:221`; useful for documentation |
| Terminal bytes per frame | implemented | `T/testing/terminal_bytes.rs:35` |
| Inspector | implemented | `T/devtools.rs` |
| WebAssembly | implemented by headless session plus browser page; CI builds it | `docs/webassembly.md`; I did not build it here |
| Accessibility tree, screen-reader mode, ARIA mirror | implemented; no real screen reader has been run | `docs/accessibility.md` status note |
| Accessibility of custom widgets | role, label and value | `T/widget_api/mod.rs:524` |

## 4. Probe

Crate: `<audit>/termite-probe`. It depends on the local path, default features, and **compiled in release mode** with rustc 1.100.1. The first dependency build took about 6 minutes on the shared machine.
Run: `CARGO_TARGET_DIR=<audit>/target-termite-tui cargo run --release -- 100000`.

API used: `ChartPresentation::new(rows, x, y)`, `ChartAxis::new().with_value_ticks(ChartTicks::new(ChartTickFormat::new(ChartNumberFormat::Si).with_suffix("V")))`, `ChartDataset::new(ChartDatasetKind::Line, points).with_marker(MarkerMode::Braille)`, `ChartPresentation::display`, `Node::widget(key, Widget::interactive_chart(chart, ChartInteraction))`, `Session::{headless, submit, draw, inject_interaction, poll_interaction, set_chart_view, chart_state}`, `WidgetHandle::{new, update, node}`, `CustomWidget`, `RenderedFrame::snapshot_text`, `Image::from_rgba`.

160x45 cells, 100,000 samples. **Load average was about 10 on 4 cores**, so times are upper estimates. Two runs of 40 frames:

| Case | Best | Median, run 1 / run 2 |
| --- | ---: | ---: |
| `ChartPresentation::display`, braille line | 17.8 ms | 21.1 / 27.7 ms |
| Same with log10 X | 17.5 ms | 34.2 / 37.1 ms |
| Resubmit chart and `Session::draw` | 18.5 ms | 20.6 / 31.2 ms |
| Pointer move (crosshair) and draw | 21.3 ms | 23.7 / 37.0 ms |
| Pan at 100x zoom and draw | 3.0 ms | 5.7 / 3.3 ms |
| Draw with nothing changed | under 0.01 ms | frame is cached |
| Min/max decimation only | 0.15 ms | 0.24 / 0.16 ms |
| Decimate, submit built-in chart, draw | 2.5 ms | 5.8 / 2.9 ms |
| Own `CustomWidget`: decimate, braille, draw | 1.9 ms | 7.6 / 2.2 ms |
| New 1280x720 image, cell fallback, draw | 13.8 ms | 22.1 / 17.9 ms |

One run with 1,000,000 samples: 198 ms per built-in redraw, 203 ms per pointer move, 8.5 ms decimated, 4.5 ms with `CustomWidget`.

**Decimation can be exact.** Keeping the first, minimum, maximum and last sample of each braille dot column reduced 100,000 points to 1,232 and produced identical cells. Equal-count chunks not aligned to columns did not. This was checked on one damped sine at one size, uniform in X.

### Termite defects the probe found

| Defect | Observed | Cause |
| --- | --- | --- |
| Interactive crosshair is wrong on a log X axis | pointer over 1 kHz (column 30 of 62) selected 100 kHz; marker was drawn between 1 and 10 Hz | `column_value` and `project` interpolate linearly, `T/chart_interaction.rs` :645 and :1010 |
| Cursor marker missing for right-axis data | value 10 on a 0..100 right axis, left axis 0..1: no marker | `draw_cursor` always uses `chart.y` |
| Tooltip loses small values | x = 4 ms printed as `0`, y = 3.4 mA printed as `0` | `format_value` uses two decimals from 1e-3 up, `T/chart_interaction.rs` |

The third behaviour is documented (`docs/dashboard-protocol.md`, "Interactive charts"), so it needs a new option rather than a silent change.

## 5. Gaps for a waveform viewer

| Gap | Where | Why |
| --- | --- | --- |
| Decimation and min/max pyramid over simulator storage | simulator | tied to our data layout; also handles non-uniform time steps |
| `WaveView`: stacked lanes, shared X, many Y axes, log X | simulator (`CustomWidget`) | core of the product; no upstream wait |
| Two cursors, delta, interpolated readout, measurements | simulator | circuit-specific |
| Engineering format from f to T, SPICE suffix rules | simulator; offer pico/femto prefixes upstream | shared with the CLI |
| dB, phase, Bode, Nyquist, Smith, FFT views | simulator | domain-specific |
| Digital lanes and buses | simulator | domain-specific |
| Legend toggle, trace colours, trace picker | simulator, with `Tree` or `Table` | simple |
| Progressive waveform during a run | simulator | channel plus `Waker`; limit repaint rate |
| SPICE Tree-sitter grammar | simulator repository, registered through the public API | SPICE dialects vary; upstream has no need for it |
| Fallback lexer hook for `Editor` | upstream | avoids a C grammar where our own Rust lexer is enough |
| Editor diagnostics (underline, gutter marks), find | upstream | generic; until then show errors in a table that moves the caret |
| Crosshair, zoom and pan on log axes; right-axis cursor | upstream fix | plain bugs |
| Chart decimation before raster, NaN as a gap | upstream | generic; NaN handling must be opt-in under its policy |
| Tooltip number format option | upstream | generic |
| Kitty compression or PNG, detection by query | upstream | needed for pixel plots over SSH |
| Damage-limited repaint | upstream, not blocking | already listed as its main open performance task |

Tree-sitter grammars compile C. If "entirely in Rust" is meant strictly, do not enable `syntax`; use the lexer hook instead. `libc`-level system crates remain through Crossterm.

## 6. House style to copy

### justfile

- Header comment, `set shell := ["bash", "-euo", "pipefail", "-c"]`, tool overrides through `env_var_or_default` (`justfile:1-26`).
- An `msrv` variable; the default recipe is `just --list --unsorted`.
- Rule-line section headings, one comment above every recipe, and `[group('build'|'quality'|'test'|'fuzz'|'run')]` on public recipes.
- `--locked` on Cargo commands; private helpers start with `_`; longer recipes use a bash shebang.
- Names: `build`, `release`, `check`, `msrv`, `doc`, `fmt`, `fmt-check`, `lint`, `spec`, `audit`, `deps`, `test`, `test-file`, `test-filter`, `coverage`, `bench`, `fuzz`, `run`.
- `just verify` is the fast local gate and `just ci` the full one. `preflight` covers CI-only failures.

### Documentation

- README with a status line and quick start; snippets are marked with `<!-- snippet: path -->` and tested against source files.
- One guide per subject in lowercase kebab-case under `docs/`: testing, benchmarks, stability, support matrix, install, fuzzing.
- `support-matrix.md` links each capability to evidence. Known limits and unfinished manual checks are written down.
- `just docs-check` fails on a missing recipe, path, link or variable. Published crates deny missing docs, and examples run as doc tests.
- Custom static site in `site/build.py`; Keep a Changelog format; CONTRIBUTING, GOVERNANCE, SECURITY and a code of conduct.
- Sentence-case headings, plain direct prose, commit subjects in the imperative without prefixes ("Begin 1.1.0 and record the 1.0.0 release").

### OpenSpec

- `openspec/project.md`, `roadmap.md`, `config.yaml` (`schema: spec-driven`), 27 capability directories in `openspec/specs/`.
- A larger feature starts in `openspec/changes/<name>/` with `proposal.md`, `design.md`, `tasks.md` and spec deltas, then moves to `changes/archive/YYYY-MM-DD-<name>/`.
- Requirements use SHALL, with GIVEN / WHEN / THEN scenarios. Checked with `openspec validate --all --strict` (CI pins 2.0.0).
- Milestones have scope, a proof application and exit criteria.

### CI (`.github/workflows/`)

| Workflow | Content |
| --- | --- |
| `foundation.yml` | openspec, site, wasm, package, clippy, minimal-versions, rustdoc, api-drift, ratatui-compat, widget-template, cookbook, coverage, fuzz-smoke, real-terminals, python-wheel, consumers, lua, windows |
| `perf.yml` | Criterion against the base branch on one runner; fails above 15% |
| `fuzz.yml` | nightly, with corpus cache and committed regressions |
| `release.yml`, `pages.yml`, `rerun-infra.yml` | tag release with dry run; website; retry jobs that never got a runner |

Common rules: read-only permissions, comment above each job saying why it exists, tool versions pinned (clippy 1.99.1, MSRV 1.88.0), one run per pull request, `cargo deny` from a prebuilt binary, weekly grouped Dependabot updates. Tests wait on conditions, never fixed sleeps.

The simulator does not need the six-language binding, ABI and packaging parts of this set-up.

## 7. Not verified

- No live terminal was used: frame times are headless and exclude terminal parsing, and no pixel protocol was seen on screen.
- WebAssembly, the `syntax` feature, Tokio and the browser transport were read, not built.
- The justfile, tests and benchmarks of Termite were not run. Its benchmark figures are the author's.
- MSRV 1.88 was not tested here.
