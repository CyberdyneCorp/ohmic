/** The link of a netlist to the simulator, which has to know what somebody changed. */

import type { Circuit as Content, NetlistDocument } from "../contracts";
import { simulatorAddress } from "../site/router";

export class Opening {
  readonly #link: HTMLAnchorElement;
  /** The address of the circuit as the page was written. */
  readonly #address: string;
  readonly #say: (text: string) => void;

  constructor(link: HTMLAnchorElement, current: () => { netlist: NetlistDocument; isChanged: boolean }, say: (text: string) => void) {
    this.#link = link;
    this.#address = link.href;
    this.#say = say;
    link.addEventListener("click", (event) => {
      const { netlist, isChanged } = current();
      say("");
      this.#link.href = this.#address;
      if (!isChanged) return;
      event.preventDefault();
      this.#openChanged(netlist).catch(() =>
        say("The netlist could not be handed to the simulator. Check the connection."),
      );
    });
  }

  /** The address holds the netlist as written, so a changed one needs its own. */
  async #openChanged({ text, files }: NetlistDocument): Promise<void> {
    const [{ HANDED_OVER, packCircuit }, { save }] = await Promise.all([
      import("../site/simulator/link"),
      import("../site/simulator/store"),
    ]);
    const circuit: Content = { kind: "netlist", netlist: { text: `${text}\n`, files } };
    const packed = await packCircuit(circuit);
    if (packed) return this.#follow({ circuit: packed });
    // Too long for an address. The simulator is on the same server, so it sees what the browser keeps for this page.
    if (save(HANDED_OVER, circuit)) return this.#follow({ [HANDED_OVER]: "" });
    this.#say(
      "This netlist is too long for a link, and the browser did not keep it for the simulator. " +
        "Copy it into the netlist editor there.",
    );
  }

  #follow(options: Record<string, string>): void {
    location.href = import.meta.env.BASE_URL + simulatorAddress(options);
  }
}
