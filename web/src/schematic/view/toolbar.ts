/** The commands above the sheet. */

import { h } from "../../dom";
import type { Session } from "../session";
import { icon, type IconName } from "./icons";

export interface ToolbarActions {
  drawings(): void;
  run(): void;
}

type State = "disabled" | "pressed" | null;

interface Command {
  icon: IconName;
  title: string;
  key?: string;
  run(): void;
  /** How the button looks now. */
  state?(): State;
}

export interface Toolbar {
  element: HTMLElement;
  refresh(): void;
}

const unless = (possible: boolean): State => (possible ? null : "disabled");

function commandsOf(session: Session): Command[][] {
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
      },
      {
        icon: "area",
        title: "Select an area",
        key: "S",
        run: () => session.setTool({ kind: "area" }),
        state: tool("area"),
      },
      {
        icon: "wire",
        title: "Draw wires",
        key: "W",
        run: () => session.setTool({ kind: "wire", from: null, first: null, done: [] }),
        state: tool("wire"),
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

export function createToolbar(session: Session, actions: ToolbarActions): Toolbar {
  const refreshers: (() => void)[] = [];
  const groups = commandsOf(session).map((commands) => {
    const buttons = commands.map(({ icon: name, title, key, run, state }) => {
      const button = iconButton(name, title, key);
      button.addEventListener("click", run);
      refreshers.push(() => {
        const now = state?.() ?? null;
        // Not `disabled`: that would take the focus away from the button.
        button.setAttribute("aria-disabled", String(now === "disabled"));
        if (key && /^(Esc|S|W)$/.test(key)) {
          button.setAttribute("aria-pressed", String(now === "pressed"));
        }
      });
      return button;
    });
    return h("div", { class: "sch-tool-group" }, ...buttons);
  });
  const drawings = h("button", { class: "button", type: "button" }, "Drawings");
  drawings.addEventListener("click", actions.drawings);
  const run = h(
    "button",
    { class: "button button-run", type: "button", title: "Run (Ctrl+Enter)" },
    "Run",
  );
  run.addEventListener("click", actions.run);
  const element = h(
    "div",
    { class: "sch-toolbar", role: "group", "aria-label": "Drawing commands" },
    drawings,
    ...groups,
    run,
  );
  return { element, refresh: () => refreshers.forEach((refresh) => refresh()) };
}
