import { describe, expect, test } from "vitest";
import { noteHtml, readNote } from "../../../scripts/docs/notes";
import { constantIn, fits, hintFor, readAnswer, readAsk, searchIn } from "./ask";
import { changed, difference, splitQuery } from "./change";
import { readSlide, valueIn, withValue } from "./slide";

const TEXT = "Divider\nV1 in 0 9\nR1 in out 2k\nR2 out 0\n+ 1k tc1=0\n.op\n.end\n";
const circuit = { text: TEXT, files: { "gate.v": "assign y = a & b;\n" } };
const text = (change: string) => changed(circuit, change).text;

describe("notes", () => {
  test("a comment of each kind is read, and others are not", () => {
    expect(readNote(" = op v(out) with R1 in out 1k ")).toEqual({ kind: "claim", circuit: null, text: "op v(out) with R1 in out 1k" });
    expect(readNote("try: circuit 2: without C1")).toEqual({ kind: "try", circuit: 2, text: "without C1" });
    expect(readNote("try to fail: without C1")?.kind).toBe("fail");
    expect(readNote("slide Gain: circuit 3: E1 a 0 b 0 [1 to 5]")).toEqual({ kind: "slide", circuit: 3, text: "slide Gain: E1 a 0 b 0 [1 to 5]" });
    expect(readNote("ask Gain within 2 %:\n  circuit 1: gain")).toEqual({ kind: "ask", circuit: 1, text: "ask Gain within 2 %: gain" });
    expect(readNote("a remark")).toBeNull();
  });

  test("a number of the unchanged netlist needs no button", () => {
    expect(noteHtml({ kind: "claim", circuit: null, text: "op v(out)" }, 1)).toBe("");
    const html = noteHtml({ kind: "claim", circuit: null, text: 'op v(out) with .lib "a.lib" b' }, 2);
    expect(html).toBe('<span hidden data-note="try" data-on="2" data-text="with .lib &quot;a.lib&quot; b"></span>');
  });
});

describe("changes", () => {
  test("a line takes the place of the one that starts like it, with what follows after a plus", () => {
    expect(text("with R2 out 0 2k")).toBe("Divider\nV1 in 0 9\nR1 in out 2k\nR2 out 0 2k\n.op\n.end\n");
    expect(text("without R2")).toBe("Divider\nV1 in 0 9\nR1 in out 2k\n.op\n.end\n");
  });

  test("several changes are made in turn", () => {
    expect(text("with V1 in 0 5 ; R1 in out 3k and adding .temp 85")).toContain("V1 in 0 5\nR1 in out 3k\nR2 out 0\n+ 1k tc1=0\n.op\n.temp 85\n.end");
  });

  test("a file changes where the old text stands once", () => {
    expect(changed(circuit, "in gate.v: a & b -> a | b").files["gate.v"]).toBe("assign y = a | b;\n");
    expect(changed(circuit, "in gate.v: & b ->").files["gate.v"]).toBe("assign y = a ;\n");
    expect(() => changed(circuit, "in gate.v: xor -> or")).toThrow(/does not stand once/);
    expect(() => changed(circuit, "in other.v: a -> b")).toThrow(/reads no file/);
  });

  test("a line that is not there is a mistake of the lesson", () => {
    expect(() => text("with C1 out 0 1u")).toThrow(/no single line/);
  });

  test("the query ends where the change begins, and the lines that differ are found", () => {
    expect(splitQuery("size of op i(v1) without R1")).toEqual({ query: "size of op i(v1)", change: "without R1" });
    expect(difference("a\nb\n", "a\nc\n")).toEqual({ gone: ["b"], added: ["c"] });
  });
});

describe("sliders", () => {
  test("a wide range has even steps of the logarithm, and a part gives its unit", () => {
    expect(readSlide("slide: R1 in out [100 to 10k]")).toMatchObject({ name: "R1", unit: "Ω", isNamed: false, range: { low: 100, high: 10_000, log: true } });
    expect(readSlide("slide Battery in V: V1 in 0 [-12 to 12 step 0.5]").range).toMatchObject({ low: -12, high: 12, log: false, step: 0.5 });
    expect(() => readSlide("slide: V1 in 0 [1 to 2]")).toThrow(/needs a name/);
    expect(() => readSlide("slide: R1 in 0 1k")).toThrow(/is no slider/);
  });

  test("the value is found in any spacing, also in the next line, and only it changes", () => {
    const slide = readSlide("slide: R2 out 0 [100 to 10k] tc1=0");
    expect(valueIn(TEXT, slide)).toBe("1k");
    expect(withValue(TEXT, slide, "2.2k")).toBe(TEXT.replace("+ 1k", "+ 2.2k"));
    expect(valueIn("r2   OUT  0   47 tc1=0", slide)).toBe("47");
    expect(valueIn(TEXT.replace("R2", "R3"), slide)).toBeNull();
  });

  test("two sliders share a line", () => {
    const line = "V1 a 0 sin(0 2 1k)";
    const [size, rate] = ["sin(? [1 to 5] ?)", "sin(? ? [100 to 2k])"].map((what) => readSlide(`slide X: V1 a 0 ${what}`));
    const once = withValue(line, size!, "3");
    expect(withValue(once, rate!, "500")).toBe("V1 a 0 sin(0 3 500)");
  });
});

describe("answers", () => {
  test("a question says what it asks for", () => {
    expect(readAsk("ask Peak voltage in V within 2.5 %: op v(out)")).toEqual({ label: "Peak voltage", unit: "V", tolerance: 2.5, about: "op v(out)" });
    expect(() => readAsk("ask Voltage: op v(out)")).toThrow(/is no question/);
    expect([constantIn("5e-9"), constantIn("op v(out)")]).toEqual([5e-9, null]);
    const search = searchIn("ripple is 0.5V with C1 out 0 [3300u] ic=0");
    expect(search).toMatchObject({ query: "ripple", goal: 0.5, goalUnit: "V", sample: "3300u" });
    expect(search?.change("1m")).toBe("with C1 out 0 1m ic=0");
  });

  test.each([
    ["2.25", "V", 2.25],
    ["2,25 V", "V", 2.25],
    ["2250 mV", "V", 2.25],
    ["−3e-3", "A", -3e-3],
    ["0.2 kohm", "Ω", 200],
    ["3300uF", "F", 3300e-6],
    ["5 ns", "s", 5e-9],
    ["75%", "%", 75],
    ["1 Meg", "Ω", 1e6],
    ["200 Ohm", "Ω", 200],
    ["2 Volts", "V", 2],
    ["1 Mega", "Ω", null],
    ["3 A", "V", null],
    ["", "V", null],
    ["two", "", null],
  ])("%s in %s", (text, unit, value) => {
    const answer = readAnswer(text, unit);
    if (value === null) expect(answer).toHaveProperty("mistake");
    else expect(answer).toBeCloseTo(value, 12);
  });

  test("the tolerance counts from the right value, and a hint does not give it away", () => {
    expect([fits(2.29, 2.25, 2), fits(2.3, 2.25, 2), fits(-2.29, -2.25, 2)]).toEqual([true, false, true]);
    expect(hintFor(-3, 3, 2)).toMatch(/sign/);
    expect(hintFor(3000, 3, 2)).toMatch(/power of ten/);
    expect(hintFor(4, 3, 2)).toMatch(/smaller/);
    expect(hintFor(2, 3, 2)).toMatch(/larger/);
    expect([hintFor(-4, 3, 2), hintFor(0, 3, 2)]).toEqual(Array(2).fill("The right answer is larger."));
    expect(hintFor(-3, -9, 2)).toMatch(/smaller/);
  });
});
