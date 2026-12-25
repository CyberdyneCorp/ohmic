# Terminal interface

`ohmic tui <deck>` simulates a netlist and draws the waveforms while they grow. `ohmic plot <raw file>`
opens finished results. Both need a terminal; the mouse works where the terminal supports it.

Press `?` for the full list of keys. The most useful ones:

| Key | |
| --- | --- |
| `r`, `x`, `w` | Run again, stop, run on every file change |
| `+`, `-`, arrows | Zoom in, zoom out, move |
| `{`, `}` | Zoom out and in vertically |
| `f`, `y`, `l` | Fit everything, fit the y axis, logarithmic x axis |
| Tab | Switch between the signal list and the plot |
| Space, `o`, `m` | Show or hide the signal, show only it, move it to another pane |
| `d` | Switch a pane between magnitude, decibels and phase |
| `/` | Filter the signals |
| `a`, `b`, `c` | Cursor A, cursor B, remove the cursors |
| `<`, `>`, `z` | Previous sample, next sample, zoom to the cursors |
| `v` | Switch between the plot and a table of values |
| `[`, `]` | Previous and next result |
| `n`, `N`, `i` | Next and previous message about the netlist, next source file |
| `t`, `:`, `q` | Dark or light theme, find a command, quit |

| Mouse | |
| --- | --- |
| Wheel | Zoom around the pointer |
| Shift and wheel | Zoom vertically |
| Click, right click | Place cursor A, cursor B |
| Drag | Move the plot or a cursor |
| Right drag | Zoom to a range |

A netlist with errors opens too: the messages are shown with the source text, and the simulation
runs again after the file is corrected.
