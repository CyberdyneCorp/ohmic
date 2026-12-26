/** The colours and fonts of the page, for drawing on a canvas. */

export interface Theme {
  screen: string;
  grid: string;
  axis: string;
  ink: string;
  soft: string;
  cursor: string;
  /** By number, from 1. */
  channels: string[];
  code: string;
  panel: string;
}

export function themeOf(element: HTMLElement): Theme {
  const style = getComputedStyle(element);
  const read = (name: string) => style.getPropertyValue(`--${name}`).trim() || "#888888";
  return {
    screen: read("screen"),
    grid: read("graticule"),
    axis: read("graticule-axis"),
    ink: read("screen-ink"),
    soft: read("screen-soft"),
    cursor: read("cursor"),
    channels: Array.from({ length: 7 }, (_, id) => read(`channel-${Math.max(1, id)}`)),
    code: read("font-code"),
    panel: read("font-panel"),
  };
}

export type Rgb = readonly [number, number, number];

export function rgb(colour: string): Rgb {
  const part = (at: number) => Number.parseInt(colour.slice(at, at + 2), 16) || 0;
  return [part(1), part(3), part(5)];
}

export const mixed = (a: Rgb, b: Rgb, share: number): Rgb => [
  a[0] + (b[0] - a[0]) * share,
  a[1] + (b[1] - a[1]) * share,
  a[2] + (b[2] - a[2]) * share,
];

const text = (colour: Rgb) => `rgb(${colour.map(Math.round).join(" ")})`;

/**
 * The colour of a trace. Steps run from dim to bright, never so dim that they
 * vanish, and the chosen one has the plain colour of the channel.
 */
export function traceColour(theme: Theme, channel: number, tone: number, strong: boolean): string {
  const colour = theme.channels[channel] ?? theme.ink;
  if (strong) return colour;
  return text(mixed(rgb(theme.screen), rgb(colour), 0.4 + 0.4 * tone));
}

/** 256 colours from the dark screen to a bright trace, as pixels of a canvas. */
export function heat(theme: Theme): Uint32Array {
  const stops = [theme.screen, theme.axis, theme.channels[1]!, theme.cursor].map(rgb);
  const bytes = new Uint8ClampedArray(4 * 256);
  for (let i = 0; i < 256; i++) {
    const place = (i / 255) * (stops.length - 1);
    const stop = Math.min(Math.floor(place), stops.length - 2);
    bytes.set([...mixed(stops[stop]!, stops[stop + 1]!, place - stop), 255], 4 * i);
  }
  return new Uint32Array(bytes.buffer);
}
