/** The commands that a narrow window has behind a button, while a wide one shows them side by side. */

import { h } from "../../dom";

/** Choosing a command closes the menu, and a switch leaves it open. */
export function createMenu(...commands: HTMLElement[]): HTMLElement {
  const id = "tools-menu";
  const button = h(
    "button",
    { class: "button tools-more", type: "button", "aria-expanded": "false", "aria-controls": id },
    "More",
  );
  const list = h("div", { class: "tools-menu", id }, ...commands);
  const element = h("div", { class: "tools-rest" }, button, list);
  const isOpen = () => element.classList.contains("open");
  const show = (open: boolean) => {
    element.classList.toggle("open", open);
    button.setAttribute("aria-expanded", String(open));
  };
  /** The focus must not be on something that is hidden. */
  const close = () => {
    if (!isOpen()) return;
    if (list.contains(document.activeElement)) button.focus();
    show(false);
  };
  button.addEventListener("click", () => show(!isOpen()));
  list.addEventListener("click", ({ target }) => {
    if (target instanceof Element && target.closest("a, button")) close();
  });
  element.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !isOpen()) return;
    event.stopPropagation();
    close();
  });
  element.addEventListener("focusout", ({ relatedTarget }) => {
    if (relatedTarget instanceof Node && !element.contains(relatedTarget)) show(false);
  });
  // A touch beside it moves no focus.
  const outside = ({ target }: PointerEvent) => {
    if (!element.isConnected) return removeEventListener("pointerdown", outside);
    if (target instanceof Node && !element.contains(target)) show(false);
  };
  addEventListener("pointerdown", outside);
  return element;
}
