/** The two dialogs: drawings to open or save, and help. */

import type { SchematicDocument } from "../../contracts";
import { emptySchematic } from "../../contracts";
import { createDialog, entryList, keyTable } from "../../dialog";
import { h } from "../../dom";
import { SCHEMATIC_EXAMPLES } from "../examples";
import { ReadError, parseSchematic } from "../model/read";
import { loadDrafts } from "../storage";
import { CATALOGUE } from "../model/catalogue";
import { PART_KEYS } from "./bin";

const MOST_BYTES = 5_000_000;

export interface DrawingsActions {
  current(): SchematicDocument;
  open(document: SchematicDocument): void;
}

export function createDrawings({ current, open }: DrawingsActions): {
  element: HTMLDialogElement;
  show(): void;
} {
  const message = h("p", { class: "error", role: "alert" });
  const recent = h("div");
  const choose = (document: SchematicDocument) => {
    dialog.close();
    open(document);
  };
  const file = h("input", { type: "file", accept: ".json,application/json", hidden: true });
  file.addEventListener("change", async () => {
    const [chosen] = file.files ?? [];
    file.value = "";
    if (!chosen) return;
    try {
      if (chosen.size > MOST_BYTES) throw new ReadError("The file is too large for a drawing");
      choose(parseSchematic(await chosen.text()));
    } catch (error) {
      message.textContent =
        error instanceof ReadError ? error.message : "The file could not be read";
    }
  });
  const action = (title: string, run: () => void) => {
    const button = h("button", { class: "button", type: "button" }, title);
    button.addEventListener("click", run);
    return button;
  };
  const actions = h(
    "div",
    { class: "sch-dialog-actions" },
    action("New drawing", () => choose(emptySchematic())),
    action("Open a file", () => file.click()),
    action("Save to a file", () => save(current())),
    file,
  );
  const examples = SCHEMATIC_EXAMPLES.map(({ document, about }) => ({
    ...{ title: document.title, about, choose: () => choose(document) },
  }));
  const list = entryList(examples);
  const dialog = createDialog("Drawings", actions, message, recent, h("h3", {}, "Examples"), list);
  const showRecent = () => {
    const drafts = loadDrafts().map(({ document, saved }) => {
      const parts = document.components.length;
      const about = `${new Date(saved).toLocaleString()}, ${parts} ${parts === 1 ? "part" : "parts"}`;
      return { title: document.title, about, choose: () => choose(document) };
    });
    const title = h("h3", {}, "Yours, saved in this browser");
    recent.replaceChildren(
      ...(drafts.length > 0 ? [title, entryList(drafts)] : []),
    );
  };
  return {
    element: dialog,
    show() {
      message.textContent = "";
      showRecent();
      dialog.showModal();
    },
  };
}

export const fileNameOf = ({ title }: SchematicDocument): string =>
  `${
    title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || "circuit"
  }.ohmic.json`;

function save(drawing: SchematicDocument): void {
  const blob = new Blob([JSON.stringify(drawing, null, 1)], { type: "application/json" });
  const address = URL.createObjectURL(blob);
  h("a", { href: address, download: fileNameOf(drawing) }).click();
  setTimeout(() => URL.revokeObjectURL(address), 10_000);
}

const EDITING: [keys: string, action: string][] = [
  ["W", "Draw a wire. Click at each corner, or drag from a pin"],
  ["R, M", "Rotate, mirror"],
  ["Del", "Delete"],
  ["Ctrl+C, X, V", "Copy, cut, paste"],
  ["Ctrl+D", "Copy and place at once"],
  ["Ctrl+Z, Ctrl+Y", "Undo, redo"],
  ["Ctrl+A", "Select everything"],
  ["S", "Select an area by dragging. Shift+click adds one part"],
  ["Arrows", "Move the selection, or the cursor"],
  [", and .", "Select the part before or after"],
  ["Enter", "Click at the cursor, or edit the values of the selected part"],
  ["Esc", "Put away what is in the hand"],
  ["C", "Show or hide the currents"],
  ["F, + and -", "Show all, larger, smaller"],
  ["Space and drag", "Move the sheet"],
  ["Ctrl+Enter", "Run the simulation"],
];

const NOTES = [
  "Drag a part from the bin, or click it and then the sheet. Hold Shift to place several.",
  "Fingers: one moves parts and the sheet, two zoom.",
  "Wires connect where an end touches a pin or another wire. A dot shows it. Wires that only cross stay apart.",
  "On a phone the rows of commands and parts move sideways. The button beside the parts shows all of them.",
  "Labels with the same name are connected, and the name is the one in the netlist.",
  "Probes choose what the oscilloscope shows. A current probe counts the current into the pin.",
  "After a run, charges move along the wires in the direction of the current. Ten times the current looks 1.6 times as fast, so that small currents stay visible; True speeds are in proportion.",
  "Wires are grey at 0 V, orange above and blue below. The bar under the sheet leads through the time of a .tran.",
  "Numbers take the suffixes f p n u m k meg g t. In SPICE, M means milli and meg means mega.",
  "The button with a knob beside a value gives it a slider at the bottom of the page. The circuit runs while you move it.",
  "The op-amp is a model with gain, bandwidth, slew rate and output limits. It has no supply pins, and only its output resistance limits its current.",
  "Gates and blocks with Verilog connect to analog parts directly. Their levels are 0 V and 5 V, unless you change them.",
  "A thick wire is a bus. With the label d, the labels d0, d1 and so on are its bits, and d0 is the lowest.",
  '"Draw it" above an edited or opened netlist makes a drawing of it. Parts with the same name keep their places, and undo brings the old drawing back.',
  '"Other elements" in the bin has a box for whatever has no symbol: it takes any statement and names for its pins.',
  "The body of a MOSFET is connected to its source. The switch closes when its + control pin is above the threshold.",
];

export function createHelp(): HTMLDialogElement {
  const parts = CATALOGUE.flatMap(({ kind, title }): [string, string][] => {
    const key = PART_KEYS[kind];
    return key ? [[key, title]] : [];
  });
  return createDialog(
    "Drawing circuits",
    h("ul", { class: "sch-notes" }, ...NOTES.map((note) => h("li", {}, note))),
    h("h3", {}, "Keys on the sheet"),
    keyTable(EDITING),
    h("h3", {}, "Keys for parts"),
    keyTable(parts),
  );
}
