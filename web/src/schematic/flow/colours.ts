/** The colours of the moving picture, from `styles/tokens.css`. */

type Rgb = readonly [number, number, number];

export interface FlowColours {
  below: Rgb;
  zero: Rgb;
  above: Rgb;
  charge: string;
  edge: string;
}

function rgb(colour: string): Rgb {
  const part = (at: number) => Number.parseInt(colour.slice(at, at + 2), 16) || 0;
  return [part(1), part(3), part(5)];
}

export function coloursOf(element: Element): FlowColours {
  const style = getComputedStyle(element);
  const read = (name: string) => style.getPropertyValue(`--${name}`).trim();
  return {
    below: rgb(read("volt-below")),
    zero: rgb(read("volt-zero")),
    above: rgb(read("volt-above")),
    charge: read("charge"),
    edge: read("charge-edge"),
  };
}

/** Shades between two colours. Fewer strokes are needed when wires share one. */
const SHADES = 48;
/** Below 1, so that 15 V behind a transformer still have a colour beside 170 V in front of it. */
const BEND = 0.6;

/** From one colour below ground over the one of ground to another above it. */
export function voltColour({ below, zero, above }: FlowColours, volts: number, most: number): string {
  const share = most > 0 ? Math.min(Math.abs(volts) / most, 1) : 0;
  const mix = Math.round(share ** BEND * SHADES) / SHADES;
  const far = volts < 0 ? below : above;
  const parts = zero.map((from, at) => Math.round(from + (far[at]! - from) * mix));
  return `rgb(${parts.join(" ")})`;
}

/** The colours from the lowest to the highest voltage, for the legend. */
export function rampOf(colours: FlowColours, [low, high]: readonly [number, number]): string[] {
  const most = Math.max(-low, high);
  return Array.from({ length: 17 }, (_, at) => voltColour(colours, low + ((high - low) * at) / 16, most));
}
