/**
 * The schematic editor. This is a stub: it lists the components of a document,
 * and changes the value of a resistor so that its events can be tried.
 */

import type {
  Mount,
  SchematicDocument,
  SchematicEvents,
  SchematicHandle,
  SchematicOptions,
} from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import { generateNetlist } from "./netlist";

export { generateNetlist } from "./netlist";

export const mountSchematic: Mount<SchematicOptions, SchematicHandle> = (element, options) => {
  const events = new Emitter<SchematicEvents>();
  let document: SchematicDocument = options.document;
  const list = h("ul", { "aria-label": "Components" });
  const change = h("button", { class: "button", type: "button" }, "Double every resistor");
  const root = h("div", { class: "paper" }, change, list);
  element.replaceChildren(root);

  function show(): void {
    const line = ({ name, values }: SchematicDocument["components"][number]) =>
      h("li", {}, [name, ...Object.values(values)].join(" "));
    list.replaceChildren(...document.components.map(line));
  }

  change.addEventListener("click", () => {
    const components = document.components.map((component) => {
      const value = Number(component.values["value"]);
      if (component.kind !== "resistor" || !Number.isFinite(value)) return component;
      return { ...component, values: { ...component.values, value: String(value * 2) } };
    });
    document = { ...document, components };
    show();
    events.emit("change", { document, netlist: generateNetlist(document) });
  });
  show();

  return {
    on: events.on.bind(events),
    getDocument: () => document,
    setDocument(next) {
      document = next;
      show();
    },
    getNetlist: () => generateNetlist(document),
    setOperatingPoint(values) {
      root.dataset["operatingPoint"] = String(values.length);
    },
    destroy() {
      events.clear();
      root.remove();
    },
  };
};
