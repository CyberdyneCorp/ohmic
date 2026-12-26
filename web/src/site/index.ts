/** The page around the workbench. This is a stub: a title and the bench. */

import type { Mount, SiteHandle, SiteOptions } from "../contracts";
import { h } from "../dom";
import { rcCircuit } from "./example";
import "./site.css";

export const mountSite: Mount<SiteOptions, SiteHandle> = (element, { mountWorkbench }) => {
  const slot = h("div");
  const root = h(
    "div",
    { class: "site" },
    h("h1", { class: "site-title" }, "Ohmic"),
    h("p", {}, "A SPICE circuit simulator written in Rust. It runs in this page."),
    slot,
  );
  element.replaceChildren(root);
  const workbench = mountWorkbench(slot);
  workbench.open({ kind: "schematic", schematic: rcCircuit });
  return {
    on: () => () => {},
    destroy() {
      workbench.destroy();
      root.remove();
    },
  };
};
