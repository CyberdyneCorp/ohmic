/** What the page is told when a netlist gives no drawing although nothing is wrong with it. */

import type { NetlistDrawing } from "../contracts";

export const failed = (message: string): NetlistDrawing => ({
  document: null,
  diagnostics: [{ severity: "error", code: "E1190", message, hint: null, place: null }],
});

/**
 * The drawing, or why there is none. An error that a worker does not catch in a
 * promise never reaches the page, which would wait for nothing.
 */
export async function drawingOf(draw: () => Promise<NetlistDrawing>): Promise<NetlistDrawing> {
  try {
    return await draw();
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    return failed(`the netlist could not be drawn: ${why}`);
  }
}
