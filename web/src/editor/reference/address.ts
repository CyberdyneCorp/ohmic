/**
 * Where the documentation explains a statement, an element or a model.
 * `scripts/docs/reference.ts` makes these pages from the files of this folder.
 */

import { slug } from "../../docs/slug";

export type ReferencePage =
  | "analyses"
  | "statements"
  | "elements"
  | "sources"
  | "models"
  | "code-models"
  | "options"
  | "functions"
  | "systemverilog"
  | "verilog-a";

/** `heading` is that of the section, such as `.tran` or `Resistor`. */
export function referenceAddress(page: ReferencePage, heading?: string): string {
  const anchor = heading === undefined ? "" : `#${slug(heading)}`;
  return `${import.meta.env.BASE_URL}docs/reference/${page}/${anchor}`;
}
