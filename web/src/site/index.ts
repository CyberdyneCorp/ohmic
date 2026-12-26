/**
 * The page: its text is in `page/*.html` and already there when this starts.
 * This fills in the live examples and switches between the page and the
 * simulator, which loads when somebody opens it.
 */

import type { Mount, NetlistDocument, SiteHandle, SiteOptions } from "../contracts";
import { mountDemos } from "./demos";
import { SimulationQueue } from "./demos/queue";
import { parseRoute } from "./router";
import type { SimulatorView } from "./simulator";
import "./site.css";

const TITLES = { page: document.title, simulator: "Simulator – Ohmic" };

export const mountSite: Mount<SiteOptions, SiteHandle> = (element, { simulator, mountWorkbench }) => {
  const endings: (() => void)[] = [];
  const queue = new SimulationQueue(simulator);
  const page = element.querySelector<HTMLElement>("#page") ?? element;
  let view: Promise<SimulatorView> | null = null;
  /** What a link on the page wants to open, on its way to the simulator. */
  let chosen: NetlistDocument | null = null;

  const openView = async () => {
    const { SimulatorView } = await import("./simulator");
    const view = new SimulatorView(mountWorkbench);
    element.append(view.element);
    return view;
  };

  const follow = async () => {
    const route = parseRoute(location.hash);
    const before = document.documentElement.dataset["view"];
    document.documentElement.dataset["view"] = route.view;
    document.title = TITLES[route.view];
    if (route.view === "page") {
      queue.resume();
      if (view) void (await view).stop();
      const target = document.getElementById(location.hash.slice(1));
      if (before === "simulator") (target ?? document.documentElement).scrollIntoView();
      return;
    }
    queue.pause();
    const netlist = chosen;
    chosen = null;
    view ??= openView();
    const opened = await view;
    if (netlist) await opened.open({ kind: "netlist", netlist });
    else await opened.follow(route.options);
  };

  // The simulator should not wait for an example that nobody sees.
  if (parseRoute(location.hash).view === "simulator") queue.pause();
  mountDemos(page, {
    queue,
    open: (netlist) => {
      chosen = netlist;
    },
    onDestroy: (end) => endings.push(end),
  });
  const listener = () => void follow();
  addEventListener("hashchange", listener);
  listener();

  return {
    on: () => () => {},
    destroy() {
      removeEventListener("hashchange", listener);
      for (const end of endings) end();
      void view?.then((view) => view.destroy());
      element.replaceChildren();
    },
  };
};
