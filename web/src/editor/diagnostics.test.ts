import { EditorState } from "@codemirror/state";
import { describe, expect, test } from "vitest";
import type { Diagnostic } from "../contracts";
import { loadReportFixture } from "../fixtures";
import { Edits, mergeDiagnostics, visibleRange } from "./diagnostics";

const message = (from: number, to: number, file: string | null = null): Diagnostic => ({
  ...{ severity: "error", code: "E1", message: `at ${from}`, hint: null },
  place: { file, from, to, line: 1, column: 1 },
});

test("places of the simulator are places of CodeMirror", async () => {
  const { netlist, report } = await loadReportFixture();
  const shown = report.diagnostics.map(({ place }) => {
    const text = place?.file ? (netlist.files[place.file] ?? "") : netlist.text;
    const state = EditorState.create({ doc: text });
    const { from, to } = visibleRange(state.doc, place ?? { from: 0, to: 0 });
    expect(state.doc.lineAt(from).number).toBe(place?.line);
    return state.sliceDoc(from, to);
  });
  expect(shown).toEqual(["4k7", "missing", ".probe", "oops"]);
});

describe("ranges", () => {
  const { doc } = EditorState.create({ doc: "ab\n\ncd" });
  test.each([
    ["empty inside", 0, 0, [0, 1]],
    ["empty at the end of a line", 2, 2, [1, 2]],
    ["on an empty line", 3, 3, [3, 3]],
    ["beyond the text", 90, 99, [5, 6]],
    ["backwards", 5, 1, [5, 6]],
  ])("%s", (_name, from, to, expected) => {
    expect(Object.values(visibleRange(doc, { from, to }))).toEqual(expected);
  });
});

describe("edits after the simulator read the text", () => {
  const state = EditorState.create({ doc: "R1 a 0 4k7\nR2 b 0 oops" });
  test("messages move with their text, and go with it", () => {
    const edits = new Edits();
    const first = state.update({ changes: { from: 0, insert: "R0 x 0 1\n" } });
    const second = first.state.update({ changes: { from: 16, to: 19 } });
    edits.add(null, first.changes);
    edits.add(null, second.changes);
    expect(edits.move(message(7, 10))).toBeNull();
    const { from = 0, to = 0 } = edits.move(message(18, 22))?.place ?? {};
    expect(second.state.sliceDoc(from, to)).toBe("oops");
    expect(edits.move(message(7, 10, "a.lib"))?.place?.from).toBe(7);
  });
});

test("the same message appears once, errors first", () => {
  const warning: Diagnostic = { ...message(1, 2), severity: "warning", message: "w" };
  const merged = mergeDiagnostics([warning, message(9, 10)], [message(3, 4), message(9, 10)]);
  expect(merged.map(({ message }) => message)).toEqual(["at 3", "at 9", "w"]);
});
