/** Text must be readable in both themes: 4.5 to 1, and 3 to 1 for drawings. */

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";

const css = readFileSync(join(import.meta.dirname, "tokens.css"), "utf8");
const [light = "", dark = ""] = css.split("@media (prefers-color-scheme: dark)");
const colours = (text: string) =>
  Object.fromEntries([...text.matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]]));

function luminance(colour: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((at) => {
    const value = Number.parseInt(colour.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [low = 0, high = 0] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
}

const channels = [1, 2, 3, 4, 5, 6];
const text: [ink: string, ground: string][] = [
  ...["bench", "panel", "panel-raised", "panel-recessed"].map((ground): [string, string] => ["ink", ground]),
  ...["bench", "panel", "panel-raised"].flatMap((ground): [string, string][] => [
    ["ink-soft", ground],
    ["error", ground],
    ["warning", ground],
    ["good", ground],
  ]),
  ...["paper-ink", "paper-soft", "error", "warning"].map((ink): [string, string] => [ink, "paper"]),
  ["paper-ink", "paper-select"],
  ...["control", "run", "stop", "accent"].map((name): [string, string] => [`${name}-ink`, name]),
  ["screen-ink", "screen"],
  ["screen-soft", "screen"],
  ...channels.map((channel): [string, string] => [`channel-${channel}`, "screen"]),
  ...channels.map((channel): [string, string] => [`channel-${channel}-panel`, "panel"]),
];
const drawings: [string, string][] = [
  ["focus", "bench"],
  ["focus", "panel"],
  ["focus", "paper"],
  ["screen-focus", "screen"],
  ["edge", "panel"],
  ...["volt-below", "volt-zero", "volt-above", "charge"].map((name): [string, string] => [name, "paper"]),
  // The rim keeps a charge apart from every wire.
  ...["volt-below", "volt-zero", "volt-above", "charge"].map((name): [string, string] => [name, "charge-edge"]),
];

describe.each([
  ["light", colours(light)],
  ["dark", { ...colours(light), ...colours(dark) }],
])("%s", (_theme, palette) => {
  test.each([
    ...text.map((pair) => [...pair, 4.5] as const),
    ...drawings.map((pair) => [...pair, 3] as const),
  ])("%s on %s", (ink, ground, least) => {
    expect(contrast(palette[ink] ?? "", palette[ground] ?? "")).toBeGreaterThanOrEqual(least);
  });
});
