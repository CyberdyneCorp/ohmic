import "./styles/index.css";
import type { SiteOptions } from "./contracts";
import { SimulatorClient } from "./simulator";
import { mountSite } from "./site";

const app = document.querySelector<HTMLElement>("#app");
if (!app) throw new Error("the page has no #app");

const simulator = new SimulatorClient();

/** The bench is large, and many visitors only read the page. */
const loadWorkbench: SiteOptions["mountWorkbench"] = async (panes) => {
  const [workbench, { mountEditor }, { mountSchematic }, { mountScope }, drafting] = await Promise.all([
    import("./workbench"),
    import("./editor"),
    import("./schematic"),
    import("./scope"),
    import("./drafting"),
  ]);
  const parts = { mountEditor, mountSchematic, mountScope };
  return workbench.mountWorkbench({ simulator, drawNetlist: drafting.createDraftsman(), panes, ...parts });
};

mountSite(app, { simulator, mountWorkbench: loadWorkbench });
