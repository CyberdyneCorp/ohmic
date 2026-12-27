/** Strokes that every part of the painter uses. */

import { CHARACTER, type Rect } from "./layout";
import type { Theme } from "./theme";

type Context = CanvasRenderingContext2D;

export function write(context: Context, text: string, x: number, y: number, align: CanvasTextAlign = "left"): void {
  context.textAlign = align;
  context.textBaseline = "middle";
  context.fillText(text, x, y);
}

/** Text on the colour of the screen, so that lines do not cross it. */
export function plate(
  context: Context,
  theme: Theme,
  text: string,
  x: number,
  y: number,
  colour: string,
  align: "left" | "center" = "left",
): void {
  const width = text.length * CHARACTER + 6;
  const left = align === "left" ? x - 3 : x - width / 2;
  context.globalAlpha = 0.8;
  context.fillStyle = theme.screen;
  context.fillRect(left, y - 8, width, 16);
  context.globalAlpha = 1;
  context.fillStyle = colour;
  write(context, text, x, y, align);
}

export function within(context: Context, rect: Rect, draw: () => void): void {
  context.save();
  context.beginPath();
  context.rect(rect.left, rect.top - 1, rect.width, rect.height + 2);
  context.clip();
  draw();
  context.restore();
}
