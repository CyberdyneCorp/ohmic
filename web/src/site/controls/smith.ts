/** The Smith chart: circles of constant resistance and reactance. */

const RESISTANCES = [0.2, 0.5, 1, 2, 5];
const REACTANCES = [0.2, 0.5, 1, 2, 5];

/** Reflections reach from -1.05 to 1.05 on both axes, so that the rim is visible. */
export const SMITH_RANGE = 1.05;

export function smithChart(pen: CanvasRenderingContext2D, colour: (name: string) => string): void {
  const { clientWidth: width, clientHeight: height } = pen.canvas;
  const unit = Math.min(width, height) / (2 * SMITH_RANGE);
  const circle = (x: number, y: number, radius: number) => {
    pen.moveTo(width / 2 + (x + radius) * unit, height / 2 - y * unit);
    pen.arc(width / 2 + x * unit, height / 2 - y * unit, radius * unit, 0, 2 * Math.PI);
  };
  pen.save();
  pen.lineWidth = 1;
  pen.beginPath();
  circle(0, 0, 1);
  pen.clip();
  pen.strokeStyle = colour("graticule");
  pen.beginPath();
  for (const r of RESISTANCES) circle(r / (1 + r), 0, 1 / (1 + r));
  for (const x of REACTANCES) {
    circle(1, 1 / x, 1 / x);
    circle(1, -1 / x, 1 / x);
  }
  pen.stroke();
  pen.restore();
  pen.strokeStyle = colour("graticule-axis");
  pen.beginPath();
  circle(0, 0, 1);
  pen.moveTo(width / 2 - unit, height / 2);
  pen.lineTo(width / 2 + unit, height / 2);
  pen.stroke();
  pen.fillStyle = colour("screen-soft");
  pen.font = `12px ${getComputedStyle(pen.canvas).fontFamily}`;
  pen.textAlign = "right";
  pen.textBaseline = "bottom";
  for (const r of RESISTANCES) {
    pen.fillText(String(r), width / 2 + ((r - 1) / (r + 1)) * unit - 3, height / 2 - 2);
  }
}
