/** Asks before another circuit takes the place of a netlist that somebody edited. */

import { createDialog } from "../../dialog";
import { h } from "../../dom";

export function askToReplace(): Promise<boolean> {
  const replace = h("button", { class: "button", type: "button" }, "Open the other circuit");
  const keep = h("button", { class: "button", type: "button", autofocus: true }, "Keep my netlist");
  const dialog = createDialog(
    "Replace your netlist?",
    h("p", {}, "You edited it by hand. It stays in this browser: see File, Restore."),
    h("div", { class: "dialog-actions" }, keep, replace),
  );
  document.body.append(dialog);
  return new Promise((resolve) => {
    replace.addEventListener("click", () => dialog.close("replace"));
    keep.addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(dialog.returnValue === "replace");
    });
    dialog.showModal();
  });
}
