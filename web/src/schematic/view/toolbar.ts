/** The commands above the sheet. */

import { h } from "../../dom";
import type { Session } from "../session";
import { icon, type IconName } from "./icons";
import { rove } from "./roving";
import "./tool.css";

type State = "disabled" | "pressed" | null;

interface Command {
  icon: IconName;
  title: string;
  key?: string;
  run(): void;
  /** How the button looks now. */
  state?(): State;
  /** Whether it stays pressed or not, and is no plain command. */
  isSwitch?: boolean;
  /** What else to know about it now, or an empty text. */
  note?(): string;
}

/** The switch for the moving charges. */
export interface CurrentsSwitch {
  readonly isOn: boolean;
  readonly reason: string;
  toggle(): void;
}

export interface Toolbar {
  element: HTMLElement;
  refresh(): void;
}

const unless = (possible: boolean): State => (possible ? null : "disabled");

function commandsOf(session: Session, currents: CurrentsSwitch): Command[][] {
  const hasSelection = () => unless(session.selection.size > 0);
  const canTurn = () => unless(session.selection.size > 0 || session.tool.kind === "place");
  const tool = (kind: string) => () => (session.tool.kind === kind ? "pressed" : null);
  return [
    [
      {
        icon: "select",
        title: "Select and move",
        key: "Esc",
        run: () => session.setTool({ kind: "select" }),
        state: tool("select"),
        isSwitch: true,
      },
      {
        icon: "area",
        title: "Select an area",
        key: "S",
        run: () => session.setTool({ kind: "area" }),
        state: tool("area"),
        isSwitch: true,
      },
      {
        icon: "wire",
        title: "Draw wires",
        key: "W",
        run: () => session.setTool({ kind: "wire", from: null, first: null, done: [] }),
        state: tool("wire"),
        isSwitch: true,
      },
    ],
    [
      {
        icon: "undo",
        title: "Undo",
        key: "Ctrl+Z",
        run: () => session.undo(),
        state: () => unless(session.canUndo),
      },
      {
        icon: "redo",
        title: "Redo",
        key: "Ctrl+Y",
        run: () => session.redo(),
        state: () => unless(session.canRedo),
      },
    ],
    [
      { icon: "rotate", title: "Rotate", key: "R", run: () => session.turn(), state: canTurn },
      { icon: "mirror", title: "Mirror", key: "M", run: () => session.mirror(), state: canTurn },
      {
        icon: "copy",
        title: "Copy",
        key: "Ctrl+C",
        run: () => void session.copy(),
        state: hasSelection,
      },
      {
        icon: "paste",
        title: "Paste",
        key: "Ctrl+V",
        run: () => session.paste(),
        state: () => unless(session.canPaste),
      },
      {
        icon: "delete",
        title: "Delete",
        key: "Del",
        run: () => session.delete(),
        state: hasSelection,
      },
    ],
    [
      {
        icon: "currents",
        title: "Show currents",
        key: "C",
        run: () => currents.toggle(),
        state: () => (currents.isOn ? "pressed" : null),
        isSwitch: true,
        note: () => currents.reason,
      },
    ],
  ];
}

export function iconButton(name: IconName, title: string, key?: string): HTMLButtonElement {
  const button = h("button", {
    class: "sch-tool",
    type: "button",
    "aria-label": title,
    title: key ? `${title} (${key})` : title,
  });
  button.append(icon(name));
  return button;
}

export function createToolbar(
  session: Session,
  currents: CurrentsSwitch,
  showDrawings: () => void,
): Toolbar {
  const refreshers: (() => void)[] = [];
  const groups = commandsOf(session, currents).map((commands) => {
    const buttons = commands.map(({ icon: name, title, key, run, state, isSwitch, note }) => {
      const button = iconButton(name, title, key);
      button.addEventListener("click", run);
      refreshers.push(() => {
        const now = state?.() ?? null;
        // Not `disabled`: that would take the focus away from the button.
        button.setAttribute("aria-disabled", String(now === "disabled"));
        if (isSwitch) button.setAttribute("aria-pressed", String(now === "pressed"));
        // Screen readers read the title after the name.
        if (note) button.title = [key ? `${title} (${key})` : title, note()].filter(Boolean).join(". ");
      });
      return button;
    });
    return h("div", { class: "sch-tool-group" }, ...buttons);
  });
  const drawings = h("button", { class: "button", type: "button" }, "Drawings");
  drawings.addEventListener("click", showDrawings);
  const element = h(
    "div",
    { class: "sch-toolbar", role: "toolbar", "aria-label": "Drawing commands" },
    drawings,
    ...groups,
  );
  rove(element);
  return { element, refresh: () => refreshers.forEach((refresh) => refresh()) };
}
