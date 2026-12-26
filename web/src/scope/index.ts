/** The oscilloscope and analyser. `scope.ts` puts it together. */

import type { Mount, ScopeHandle, ScopeOptions } from "../contracts";
import { Scope } from "./scope";
import "./scope.css";

export const mountScope: Mount<ScopeOptions, ScopeHandle> = (element) => new Scope(element);
