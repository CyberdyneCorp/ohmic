/** The window that lists the keys of all parts. */

import { createDialog, keyTable } from "../../dialog";
import { h } from "../../dom";

export function createKeys(): HTMLDialogElement {
  return createDialog(
    "Keys",
    h("h3", {}, "Everywhere"),
    keyTable([
      ["Ctrl+Enter", "Run the circuit"],
      ["Ctrl+.", "Stop the simulation"],
      ["Ctrl+Z", "Undo in the drawing or the netlist, whichever has the focus"],
      ["Ctrl+Y, Ctrl+Shift+Z", "Redo"],
      ["Ctrl+C, X, V", "Copy, cut, paste"],
      ["Esc", "Close a window, a menu or a list"],
      ["Tab", "Go to the next control; arrow keys go along a row of tools"],
    ]),
    h("h3", {}, "Schematic"),
    keyTable([
      ["W", "Draw a wire"],
      ["R, M", "Rotate, mirror"],
      ["Del", "Delete"],
      [", and .", "Select the part before or after"],
      ["Enter", "Edit the values of the selected part"],
      ["C", "Show or hide the moving charges"],
      ["?", "All keys of the sheet, and the keys for parts"],
    ]),
    h("h3", {}, "Sliders"),
    keyTable([
      ["Arrows", "One step"],
      ["Page Up, Page Down", "Larger steps"],
      ["Home, End", "The ends of the range"],
    ]),
    h("h3", {}, "Netlist"),
    keyTable([
      ["Ctrl+Space", "Suggestions"],
      ["Tab", "Take a suggestion"],
      ["Ctrl+F", "Find and replace"],
    ]),
    h("h3", {}, "Oscilloscope"),
    keyTable([
      ["Arrows", "Move the picture"],
      ["+ and -", "Zoom"],
      ["0", "Fit the picture"],
    ]),
  );
}
