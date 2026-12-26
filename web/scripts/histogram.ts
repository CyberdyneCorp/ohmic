/** A histogram of the recorded Monte Carlo analysis, with the curve that theory expects. */

/** In volts: `examples/monte_carlo_filter.cir` explains both. */
const NOMINAL = Math.SQRT1_2;
const DEVIATION = (Math.SQRT1_2 / 2) * Math.hypot(0.01, 0.02);

const FROM = 0.68;
const TO = 0.735;
const BIN = 0.0025;
const [WIDTH, HEIGHT, LEFT, BOTTOM] = [440, 300, 34, 34];
const MOST = 80;

const x = (value: number) => LEFT + ((value - FROM) / (TO - FROM)) * (WIDTH - LEFT - 10);
const y = (count: number) => (1 - count / MOST) * (HEIGHT - BOTTOM - 8) + 8;

export function count(values: number[]): number[] {
  const bins = Array.from({ length: Math.round((TO - FROM) / BIN) }, () => 0);
  for (const value of values) {
    const bin = Math.floor((value - FROM) / BIN);
    if (bins[bin] === undefined) throw new Error(`${value} V does not fit into the histogram`);
    bins[bin] += 1;
  }
  return bins;
}

export function histogram(text: string): string {
  const values = text.trim().split("\n").map(Number);
  const bars = count(values).map((many, bin) => {
    const left = x(FROM + bin * BIN) + 0.75;
    const width = x(FROM + BIN) - x(FROM) - 1.5;
    return `<rect x="${left.toFixed(1)}" y="${y(many).toFixed(1)}" width="${width.toFixed(1)}" height="${(y(0) - y(many)).toFixed(1)}"/>`;
  });
  const curve = Array.from({ length: 111 }, (_, index) => {
    const value = FROM + (index * (TO - FROM)) / 110;
    const share = Math.exp(-(((value - NOMINAL) / DEVIATION) ** 2) / 2) / (DEVIATION * Math.sqrt(2 * Math.PI));
    return `${x(value).toFixed(1)} ${y(share * BIN * values.length).toFixed(1)}`;
  });
  const label = (at: number, name: string) => `<text x="${x(at).toFixed(1)}" y="${HEIGHT - 12}" text-anchor="middle">${name}</text>`;
  const rows = [20, 40, 60].map(
    (many) => `<path class="chance-grid" d="M${LEFT} ${y(many)}H${WIDTH - 10}"/><text x="${LEFT - 6}" y="${y(many) + 4}" text-anchor="end">${many}</text>`,
  );
  return [
    `<svg class="chance paper" viewBox="0 0 ${WIDTH} ${HEIGHT}" role="img" aria-label="Histogram of ${values.length} gains, centred on 707 millivolts, most within 16 millivolts of it">`,
    ...rows,
    `<g class="chance-bars">${bars.join("")}</g>`,
    `<path class="chance-curve" d="M${curve.join("L")}"/>`,
    `<path class="chance-axis" d="M${LEFT} ${y(0)}H${WIDTH - 10}"/>`,
    label(0.69, "690 mV"),
    label(0.707, "707 mV"),
    label(0.725, "725 mV"),
    "</svg>",
  ].join("\n");
}
