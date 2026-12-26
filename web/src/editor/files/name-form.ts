/** Asks for the name of a file, in a row below the tabs. */

import { h } from "../../dom";
import { nameProblem } from "./names";

export class NameForm {
  readonly element = h("div", { class: "editor-name" });

  /** `done` gets a valid name. Another call replaces an open form. */
  ask(label: string, initial: string, taken: string[], done: (name: string) => void): void {
    const input = h("input", { class: "field", type: "text", value: initial, spellcheck: "false" });
    const problem = h("p", { class: "error", role: "alert" });
    const cancel = h("button", { class: "button", type: "button" }, "Cancel");
    const form = h(
      "form",
      {},
      h("label", {}, h("span", {}, label), input),
      h("button", { class: "button", type: "submit" }, "OK"),
      cancel,
      problem,
    );
    cancel.addEventListener("click", () => this.close());
    form.addEventListener("keydown", ({ key }) => {
      if (key === "Escape") this.close();
    });
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const name = input.value.trim();
      const found = nameProblem(name, taken);
      problem.textContent = found ?? "";
      if (found) return input.focus();
      this.close();
      done(name);
    });
    this.element.replaceChildren(form);
    input.focus();
    input.select();
  }

  close(): void {
    this.element.replaceChildren();
  }
}
