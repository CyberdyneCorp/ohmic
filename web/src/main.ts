import "./styles/index.css";
import type { SiteOptions } from "./contracts";
import { SimulatorClient } from "./simulator";
import { mountSite } from "./site";

const app = document.querySelector<HTMLElement>("#app");
if (!app) throw new Error("the page has no #app");

const simulator = new SimulatorClient();

/** The bench is large, and many visitors only read the page. */
const loadWorkbench: SiteOptions["mountWorkbench"] = async (element, panes) => {
  const [{ mountWorkbench }, { mountEditor }, { mountSchematic }, { mountScope }] = await Promise.all([
    import("./workbench"),
    import("./editor"),
    import("./schematic"),
    import("./scope"),
  ]);
  return mountWorkbench(element, { simulator, panes, mountEditor, mountSchematic, mountScope });
};

mountSite(app, { simulator, mountWorkbench: loadWorkbench });
