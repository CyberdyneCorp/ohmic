import { beforeEach, expect, test } from "vitest";
import { emptySchematic } from "../contracts";
import { History } from "./model/history";
import { netsOf } from "./model/testing";
import { Session } from "./session";

let session: Session;

beforeEach(() => {
  session = new Session(emptySchematic());
});

function put(kind: Parameters<Session["take"]>[0], x: number, y: number): void {
  session.take(kind);
  session.pointAt({ x, y });
  session.place();
}

const names = () => session.document.components.map(({ name }) => name);

test("a part is taken, turned in the hand and placed", () => {
  session.take("resistor");
  session.turn();
  session.pointAt({ x: 3.2, y: 4.9 });
  expect(session.ghost?.components[0]).toMatchObject({ at: { x: 3, y: 3 }, rotation: 90 });
  session.place({ again: true });
  session.pointAt({ x: 9, y: 5 });
  session.place();
  expect(names()).toEqual(["R1", "R2"]);
  expect(session.tool.kind).toBe("select");
  expect(session.selected?.name).toBe("R2");
});

test("a wire ends on a pin, or where it is clicked twice", () => {
  put("resistor", 0, 0);
  put("resistor", 10, 5);
  session.startWire({ x: 2, y: 0 });
  session.pointAt({ x: 5, y: 0 });
  session.fixWire();
  expect(session.tool.kind).toBe("wire");
  session.pointAt({ x: 8, y: 5 });
  session.fixWire();
  expect(session.tool.kind).toBe("select");
  expect(netsOf(session.document)).toContain("R1.b R2.a");
  session.undo();
  expect(session.document.wires).toEqual([]);

  session.startWire({ x: 2, y: 0 });
  session.pointAt({ x: 5, y: 9 });
  session.fixWire();
  session.fixWire();
  expect(session.document.wires.length).toBe(2);
});

test("escape drops a wire and keeps the drawing", () => {
  session.startWire({ x: 0, y: 0 });
  session.pointAt({ x: 5, y: 0 });
  session.cancel();
  expect(session.wire).toEqual([]);
  expect(session.canUndo).toBe(false);
});

test("a drag is one step, and only when it is dropped", () => {
  put("resistor", 0, 0);
  const before = session.document;
  session.drag({ x: 1, y: 0 });
  session.drag({ x: 4, y: 0 });
  expect(session.document).toBe(before);
  expect(session.visible).not.toBe(before);
  session.drop();
  session.undo();
  expect(session.document).toBe(before);
  session.redo();
  expect(session.document.components[0]?.at.x).toBe(2);
});

test("typing a value is undone at once, and two values apart", () => {
  put("resistor", 0, 0);
  const { id } = session.selected ?? { id: "" };
  for (const text of ["2", "22", "22k"]) session.setValue(id, "value", text);
  session.setName(id, "R9");
  session.undo();
  expect(session.document.components[0]).toMatchObject({ name: "R1", values: { value: "22k" } });
  session.undo();
  expect(session.document.components[0]?.values["value"]).toBe("1k");
});

test("copy, paste and delete", () => {
  put("diode", 0, 0);
  session.copy();
  session.paste();
  session.pointAt({ x: 20, y: 0 });
  session.place();
  expect(names()).toEqual(["D1", "D2"]);
  session.delete();
  expect(names()).toEqual(["D1"]);
  expect(session.selection.size).toBe(0);
});

test("a probe jumps to a pin and tells its signal", () => {
  const probed: string[] = [];
  session.events.on("probe", (signal) => probed.push(signal));
  put("resistor", 0, 0);
  put("current-probe", -1.2, 0.8);
  put("voltage-probe", 2.4, 0.9);
  expect(probed).toEqual(["i(v_r1)", "v(r1_b)"]);
});

test("stepping goes through the parts and starts again", () => {
  put("resistor", 0, 0);
  put("diode", 0, 9);
  session.select([]);
  const seen = [1, 1, 1, -1].map((by) => {
    session.step(by as 1 | -1);
    return session.selected?.name;
  });
  expect(seen).toEqual(["R1", "D1", "R1", "D1"]);
});

test("the history has a limit, and a new step ends redo", () => {
  const history = new History(0);
  for (let state = 1; state <= 300; state++) history.push(state);
  for (let step = 0; step < 300; step++) history.undo();
  expect(history.present).toBe(100);
  history.redo();
  history.push(-1);
  expect(history.canRedo).toBe(false);
});

test("an opened file keeps the ending of its language", () => {
  session = new Session({
    ...emptySchematic(),
    components: [{ id: "a", kind: "module", name: "N1", at: { x: 0, y: 0 }, rotation: 0, mirrored: false, values: {} }],
  });
  const named = (file: string) => {
    session.setSource("a", file, "module m(input a); endmodule");
    return session.document.components[0]?.values["file"];
  };
  expect(["my gate.sv", "gate.SV", "gate.txt", "gate"].map(named)).toEqual(["my_gate.sv", "gate.sv", "gate.v", "gate.v"]);
});
