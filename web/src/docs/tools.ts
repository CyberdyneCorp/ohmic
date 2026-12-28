/** What the page loads once a netlist runs: the simulator, and what shows its results. */

import { SimulatorClient } from "../simulator";

export const simulator = new SimulatorClient();

export { Display } from "./display";
export { Screen } from "./screen";
export { numbers } from "./numbers";
