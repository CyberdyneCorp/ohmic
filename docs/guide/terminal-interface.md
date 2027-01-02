# Terminal interface

| Command | What it opens |
| --- | --- |
| `ohmic tui` | A new netlist that starts from a small working circuit |
| `ohmic tui <deck>` | A netlist, which is simulated at once. If there is no such file, a new netlist under that name |
| `ohmic plot <raw file>` | Finished results, without a netlist |

It needs a terminal; the mouse works where the terminal supports it. Nothing is written to disk until
you save, except what a [script](#scripts) writes.

## Write and simulate

1. Type the netlist. The first line is its title.
2. Press F5. The text is simulated as it stands, saved or not.
3. The results open by themselves: the scope for `.tran`, `.ac`, `.dc` and `.noise`, a list of values
   for `.op`, `.tf` and other single results. With both, the scope comes first; `[` and `]` go to the others.
   The results of `.meas` stand below the scope, or only on their own tab when the window is low.
4. If there is an error, its line is marked and the cursor goes there. F8 goes to the next message.
   The marks follow their lines while you edit, and update on the next run.
   Warnings about the results, such as a part of the circuit without a path to ground, are counted in the
   title line and are the last messages of the list.
5. Press Ctrl+S to save.

In a window of 110 columns or more the netlist stands beside the results, and `h` hides it. In a
smaller one they take turns. The keyboard belongs to one side: Ctrl+E goes to the other. While you
write, letters are text; Esc goes to the results, where single letters are commands, and `e` goes back.
The last line shows the keys that apply.

| Key, anywhere | |
| --- | --- |
| F5 or Ctrl+R | Simulate |
| Ctrl+S, F2 | Save, save under another name |
| Ctrl+E | Netlist or results |
| F8 | Next message |
| Ctrl+L | Load what another program wrote to the file |
| Ctrl+P, F1 | Find a command, help |
| Ctrl+Q | Quit |

| Key, while writing | |
| --- | --- |
| Shift and arrows, Ctrl+A | Select, select everything |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+Left, Ctrl+Right | Move by a word |
| Ctrl+Home, Ctrl+End | Start, end of the netlist |
| Tab | Spaces to the next multiple of 8 columns |
| Esc | To the results |

Ctrl+V pastes what was copied here. To paste from other programs use the paste key of the terminal. Copied text also
reaches the system clipboard if the terminal allows it.

## Files

- Quitting with unsaved edits asks whether to save (`s`), discard (`d`) or stay (Esc).
- Saving asks before it replaces a file that you have not seen, or that changed since you opened it.
- When another program changes the file, the new text is shown if you have no unsaved edits. If you
  have, your text stays and the last line says so: Ctrl+L loads the other text, and Ctrl+Z brings yours back.
- `w` simulates on every change of the file or of an included one, and after every save.
- Paths in `.include` and `.lib` start from the folder of the netlist. A netlist without a name uses
  the folder in which you started `ohmic`.
- Included files are shown with `i`, but edited elsewhere.

## Scripts

A `.control` script runs with F5 as with [`ohmic run`](scripts.md). Each analysis gets a tab, up to
40 of them, and the printed text is on the tab `script`. An analysis that [pauses](scripts.md#stopping-a-transient-analysis) has one tab, also after `resume`. Other programs cannot be started from here.
A script can write files in the folder of the netlist, such as with `write` or `wrdata`, also when the netlist is not saved. Other
places need [`ohmic run --allow-write`](command-line.md#who-may-write-files). Opening
a deck runs its script too.

## Look at the results

These keys work while the results have the keyboard. Press `?` for the full list.

| Key | |
| --- | --- |
| `r`, `x`, `w` | Simulate, stop, simulate on every file change |
| `+`, `-`, arrows | Zoom in, zoom out, move |
| `{`, `}` | Zoom out and in vertically |
| `f`, `y`, `l` | Fit everything, fit the y axis, logarithmic x axis |
| Tab | Switch between the signal list and the plot |
| Space, `o`, `m` | Show or hide the signal, show only it, move it to another pane |
| `d` | Switch a pane between magnitude, decibels and phase, or between the ways to write the numbers of buses |
| `g`, `u` | Group signals to a bus, show or hide the bits of the bus |
| `/` | Filter the signals |
| `a`, `b`, `c` | Cursor A, cursor B, remove the cursors |
| `<`, `>`, `z` | Previous sample, next sample, zoom to the cursors |
| `v` | Switch between the plot and a table of values |
| `[`, `]` | Previous and next result |
| `e`, `h` | Edit the netlist, show or hide it beside the results |
| `n`, `N`, `i` | Next and previous message about the netlist, next included file |
| `t`, `:`, `q` | Dark or light theme, find a command, quit |

### Buses

A bus shows several bits as one number over time. The vectors at the pins of [Verilog modules](verilog.md) are in the list below
**Buses**, and the first two come up by themselves. For others press `g` and write the bits, the highest first: `d[7:0]` for `d7` to
`d0`, or `sum=c,s1,s0`. Voltages work too, as [on the command line](command-line.md#value-change-dumps). Your buses stay when you simulate again.

```text
  trial│═╳═ 80 ═╳═ c0 ═╳═ a0 ═╳═ 90 ═╳═ 88 ═
    [7]│▁│▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
```

- `╳` is a change, `▒` more than one within a character, `░` an unknown value and `─` one that nothing drives. A number
  stands only where all of its digits fit; zoom in, or place a cursor to read it.
- `d` goes through hexadecimal, unsigned, signed and binary, for all buses of the pane.
- If a pane has more rows than it can show, its title counts them. Up and Down move through them while the plot has the keyboard.
- With `v` the table has the numbers at every time.

| Mouse | |
| --- | --- |
| Wheel | Zoom around the pointer |
| Shift and wheel | Zoom vertically |
| Click, right click | Place cursor A, cursor B |
| Drag | Move the plot or a cursor |
| Right drag | Zoom to a range |
