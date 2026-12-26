import { expect, test } from "vitest";
import { boxOfWords } from "./labels";

const widthOf = (text: string, strong: boolean): number => {
  const { left, right } = boxOfWords({ text, x: 0, y: 0, anchor: "start", strong });
  return right - left;
};

// Measured in a browser with the fonts of the page.
test.each([
  ["M5", true, 1.64],
  ["Re", true, 1.33],
  ["47 kΩ", false, 2.96],
  ["0.4 V, 100 kHz", false, 6.97],
  ["wmax=1", false, 3.95],
])("the room of %j is as wide as the words", (text, strong, width) => {
  expect(Math.abs(widthOf(text, strong) - width)).toBeLessThan(0.1);
});
