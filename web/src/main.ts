import { mountEditor } from "./editor";
import { mountSchematic } from "./schematic";
import { mountScope } from "./scope";
import { SimulatorClient } from "./simulator";
import { mountSite } from "./site";
import "./styles/index.css";
import { mountWorkbench } from "./workbench";

const app = document.querySelector<HTMLElement>("#app");
if (!app) throw new Error("the page has no #app");

const simulator = new SimulatorClient();
mountSite(app, {
  mountWorkbench: (element) =>
    mountWorkbench(element, { simulator, mountEditor, mountSchematic, mountScope }),
});
