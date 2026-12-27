import { expect, test } from "vitest";
import type { LinesPlot } from "../views/plot";
import { CHARACTER, fitted } from "./layout";
import { Painter } from "./painter";
import type { Theme } from "./theme";

const NAME = "v(a_node_with_a_very_long_name_indeed_for_a_phone)";

test("a text that fits stays as it is", () => {
  expect(fitted("v(in)  2.00 V/div", "v(in)", 17 * CHARACTER)).toBe("v(in)  2.00 V/div");
});

test("a long name loses its middle, and the scale stays", () => {
  expect(fitted(`${NAME}  200 mV/div`, NAME, 30 * CHARACTER)).toBe("v(a_node_…a_phone)  200 mV/div");
});

test("where not even the values fit, the end goes", () => {
  expect(fitted("v(in)  1.000 V  2.000 V  3.000 V", "v(in)", 16 * CHARACTER)).toBe("v(in)  1.000 V …");
  expect(fitted("v(in)", "v(in)", 0)).toBe("…");
});

/** A canvas that only notes the texts and where they begin. */
function noting(texts: { text: string; x: number }[]): CanvasRenderingContext2D {
  const known: Record<string, unknown> = {
    fillText: (text: string, x: number) => texts.push({ text, x }),
    measureText: (text: string) => ({ width: text.length * CHARACTER }),
  };
  return new Proxy(known, {
    get: (target, key) => target[String(key)] ?? (() => undefined),
  }) as unknown as CanvasRenderingContext2D;
}

test("no entry of the legend passes the edge of the screen", () => {
  const texts: { text: string; x: number }[] = [];
  const legend = [{ channel: 0, name: NAME, text: `${NAME}  200 mV/div` }];
  const axis = { kind: "time", unit: "s", range: [0, 1], log: false };
  const plot = { kind: "lines", axis, full: [0, 1], panes: [], legend, trigger: null } as unknown as LinesPlot;
  const theme = { channels: [], ink: "", screen: "", code: "" } as unknown as Theme;
  new Painter(noting(texts), theme).paint(
    plot,
    { width: 320, height: 300, ratio: 1 },
    { cursors: null, hover: null, legend: null },
  );
  const entry = texts.find(({ text }) => text.startsWith("v(a_"));
  expect(entry?.text).toContain("200 mV/div");
  expect((entry?.x ?? 0) + (entry?.text.length ?? 0) * CHARACTER).toBeLessThanOrEqual(320 - 12);
});
