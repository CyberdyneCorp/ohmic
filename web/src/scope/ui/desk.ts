/** What the controls work with. */

import type { Axis } from "../model/axis";
import type { Scene } from "../model/scene";
import type { State } from "../model/state";

export interface Desk {
  state(): State;
  /** The table and channels on the screen now. */
  scene(): Scene;
  /** The horizontal axis on the screen, if the view has one. */
  axis(): Axis | null;
  /** Replaces parts of the state and draws again. */
  change(part: Partial<State>): void;
}
