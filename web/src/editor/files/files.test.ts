import { expect, test } from "vitest";
import { Drafts } from "./drafts";
import { fileNameFromTitle, missingFiles, nameProblem, placeFiles } from "./names";
import { readFile } from "./transfer";

test.each(["", "/etc/passwd", "../a", "a/../b", "a//b", "c:x", "a\\b", "netlist.cir", "taken.lib"])(
  "the name %j is refused",
  (name) => expect(nameProblem(name, ["taken.lib"])).not.toBeNull(),
);

test("other names are fine", () => {
  for (const name of ["a.lib", "models/My Parts.lib"]) expect(nameProblem(name, [])).toBeNull();
});

test("an opened file goes where an include waits for it", () => {
  const text = 't\n.include "models/BJT.lib"\n.lib corners.lib tt\n.lib own\n.endl\n';
  const document = { text, files: {} };
  expect(missingFiles(document)).toEqual(["models/BJT.lib", "corners.lib"]);
  const next = placeFiles([{ name: "bjt.lib", text: "* b" }, { name: "x.txt", text: "* x" }], document);
  expect(next).toEqual({ text, files: { "models/BJT.lib": "* b", "x.txt": "* x" } });
});

test("a buffer waits for its IBIS file, whose text is no netlist", () => {
  const text = "t\nB1 vdd 0 p in file='chips/Bus.ibs' pin=1\nB2 a 0 v={file} file=no.ibs\nB3 file 0 v=1\n.inc x.ibs\n";
  expect(missingFiles({ text, files: { "x.ibs": ".include y.lib\n" } })).toEqual(["chips/Bus.ibs"]);
  const next = placeFiles([{ name: "bus.ibs", text: "[IBIS Ver] 4.2" }], { text, files: {} });
  expect(Object.keys(next.files)).toEqual(["chips/Bus.ibs"]);
});

test("a netlist replaces the main file and brings its includes", () => {
  const opened = [
    { name: "parts.cir", text: "* parts" },
    { name: "main.cir", text: "m\n.include sub/parts.cir\n" },
  ];
  const next = placeFiles([...opened].reverse(), { text: "old", files: { a: "" } });
  expect(next.text).toContain("sub/parts.cir");
  expect(next.files).toEqual({ "sub/parts.cir": "* parts" });
});

test("files become text with plain line ends", async () => {
  const latin = new File([Uint8Array.of(0x31, 0xb5, 13, 10)], "a.lib");
  expect(await readFile(latin)).toEqual({ name: "a.lib", text: "1µ\n" });
  await expect(readFile(new File(["a\0b"], "b.bin"))).rejects.toThrow("not a text file");
});

test("a saved netlist is named after its title", () => {
  expect(fileNameFromTitle("RC low-pass: 1 kHz!\nR1")).toBe("rc-low-pass-1-khz.cir");
  expect(fileNameFromTitle("\n")).toBe("netlist.cir");
});

class SmallStorage {
  value: string | null = null;
  constructor(readonly limit: number) {}
  getItem = () => this.value;
  setItem = (_key: string, value: string) => {
    if (value.length > this.limit) throw new Error("full");
    this.value = value;
  };
}
const draft = (id: string, size = 10) => ({ id, time: 1, document: { text: "x".repeat(size), files: {} } });

test("drafts replace their older version and make room", () => {
  const drafts = new Drafts(new SmallStorage(200) as unknown as Storage);
  expect(drafts.save(draft("a", 100))).toBe(true);
  expect(drafts.save(draft("a", 90))).toBe(true);
  expect(drafts.save(draft("b", 100))).toBe(true);
  expect(drafts.list().map(({ id }) => id)).toEqual(["b"]);
  expect(drafts.save(draft("c", 1000))).toBe(false);
  expect(drafts.list().map(({ id }) => id)).toEqual(["b"]);
});

test("damaged drafts are left out", () => {
  const storage = new SmallStorage(1000);
  storage.value = '[{"id":1},null,{"id":"a","time":1,"document":{"text":"t","files":{"a":2}}}]';
  expect(new Drafts(storage as unknown as Storage).list()).toEqual([]);
  storage.value = "{";
  expect(new Drafts(storage as unknown as Storage).list()).toEqual([]);
});

test("a digital module is no netlist either", () => {
  const files = { "logic.v": "module logic(a);\n.include missing.inc\nendmodule\n" };
  expect(missingFiles({ text: "t\n.parasitics top.spef instance=x1\n", files })).toEqual(["top.spef"]);
  expect(missingFiles({ text: 't\n.hdl "logic.v"\n.hdl other.v\n', files })).toEqual(["other.v"]);
});

test("a model in Verilog-A is a file of its own kind", () => {
  const text = 't\n.hdl "models/res.va"\nN1 a 0 m\n.model m res\n';
  const model = "module res(p, n);\n.include never.lib\nendmodule\n";
  expect(missingFiles({ text, files: {} })).toEqual(["models/res.va"]);
  const next = placeFiles([{ name: "res.va", text: model }], { text, files: {} });
  expect(next.files).toEqual({ "models/res.va": model });
  expect(missingFiles(next)).toEqual([]);
});
