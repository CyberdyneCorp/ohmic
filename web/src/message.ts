import { h } from "./dom";

/** A message of the simulator, whose `names` in backticks look like code. */
export function messageText(message: string): (Node | string)[] {
  return message.split("`").map((part, index, parts) => {
    // A backtick without a partner stays as it is.
    if (index % 2 === 1 && index === parts.length - 1) return `\`${part}`;
    return index % 2 === 1 ? h("code", {}, part) : part;
  });
}
