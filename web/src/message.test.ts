import { expect, test } from "vitest";
import { h } from "./dom";
import { messageText } from "./message";

test.each([
  ["`4k7` is not a `number`", "<code>4k7</code> is not a <code>number</code>"],
  ["a ` alone", "a ` alone"],
  ["`<b>`", "<code>&lt;b&gt;</code>"],
])("%s", (message, html) => {
  expect(h("p", {}, ...messageText(message)).innerHTML).toBe(html);
});
