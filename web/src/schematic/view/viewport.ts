/** Which part of the drawing is visible, and how large. */

import type { GridPoint } from "../../contracts";
import type { Box } from "../model/geometry";

/** Pixels for one grid step. */
const SCALES = { least: 5, usual: 15, most: 48 };
/** The least that shows all of a large drawing. Nobody can read it, but see where to look closer. */
const OVERVIEW = 1;
const MARGIN = 2.5;

export class Viewport {
  #scale = SCALES.usual;
  /** The place of the grid's origin on the canvas, in pixels. */
  #x = 0;
  #y = 0;

  get scale(): number {
    return this.#scale;
  }

  get transform(): { x: number; y: number; scale: number } {
    return { x: this.#x, y: this.#y, scale: this.#scale };
  }

  toGrid(x: number, y: number): GridPoint {
    return { x: (x - this.#x) / this.#scale, y: (y - this.#y) / this.#scale };
  }

  pan(dx: number, dy: number): void {
    this.#x += dx;
    this.#y += dy;
  }

  /** Changes the size and keeps the point at `x`,`y` where it is. */
  zoom(factor: number, x: number, y: number): void {
    const fixed = this.toGrid(x, y);
    const least = Math.min(SCALES.least, this.#scale);
    this.#scale = Math.min(Math.max(this.#scale * factor, least), SCALES.most);
    this.#x = x - fixed.x * this.#scale;
    this.#y = y - fixed.y * this.#scale;
  }

  /** Shows a box as large as it fits, but not larger than usual. */
  fit(box: Box | null, width: number, height: number): void {
    const { left, top, right, bottom } = box ?? { left: 0, top: 0, right: 0, bottom: 0 };
    const across = width / (right - left + 2 * MARGIN);
    const down = height / (bottom - top + 2 * MARGIN);
    this.#scale = Math.max(Math.min(across, down, SCALES.usual * 1.3), OVERVIEW);
    this.#x = width / 2 - ((left + right) / 2) * this.#scale;
    this.#y = height / 2 - ((top + bottom) / 2) * this.#scale;
  }

  /** Moves as little as needed to show a point. */
  include({ x, y }: GridPoint, width: number, height: number): void {
    const edge = this.#scale * 2;
    const inside = (value: number, size: number) => Math.min(Math.max(value, edge), size - edge);
    const [atX, atY] = [this.#x + x * this.#scale, this.#y + y * this.#scale];
    this.pan(inside(atX, width) - atX, inside(atY, height) - atY);
  }
}
