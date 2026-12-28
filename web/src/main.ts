import "./styles/index.css";
import type { SiteOptions } from "./contracts";
import { persistently } from "./retry";
import { SimulatorClient } from "./simulator";
import { mountSite } from "./site";

const app = document.querySelector<HTMLElement>("#app");
if (!app) throw new Error("the page has no #app");

const simulator = new SimulatorClient();

/** The bench is large, and many visitors only read the page. */
const loadWorkbench: SiteOptions["mountWorkbench"] = async (panes) => {
  const load = () =>
    Promise.all([
      import("./workbench"),
      import("./editor"),
      import("./schematic"),
      import("./scope"),
      import("./drafting"),
    ]);
  const [workbench, { mountEditor }, { mountSchematic }, { mountScope }, drafting] = await persistently(load);
  const parts = { mountEditor, mountSchematic, mountScope };
  return workbench.mountWorkbench({ simulator, drawNetlist: drafting.createDraftsman(), panes, ...parts });
};

mountSite(app, { simulator, mountWorkbench: loadWorkbench });
