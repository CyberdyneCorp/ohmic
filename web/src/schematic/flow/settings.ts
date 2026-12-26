/** What the browser remembers about the moving picture. */

import { type ScaleName, SCALES } from "../../charges";

const KEY = "ohmic.flow";

export interface Settings {
  isOn: boolean;
  isRepeating: boolean;
  scale: ScaleName;
  /** The rate that somebody chose, and the usual one at that time. */
  rate: { rate: number; usual: number } | null;
}

function initial(): Settings {
  const isOn = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  return { isOn, isRepeating: true, scale: SCALES[0].name, rate: null };
}

export function loadSettings(): Settings {
  const settings = initial();
  try {
    const data: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    const { isOn, isRepeating, scale } = (data ?? {}) as Record<string, unknown>;
    if (typeof isOn === "boolean") settings.isOn = isOn;
    if (typeof isRepeating === "boolean") settings.isRepeating = isRepeating;
    settings.scale = SCALES.find(({ name }) => name === scale)?.name ?? settings.scale;
  } catch {
    // Storage may be forbidden, or have something else.
  }
  return settings;
}

export function saveSettings({ isOn, isRepeating, scale }: Settings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify({ isOn, isRepeating, scale }));
  } catch {
    // It works without, until the page is closed.
  }
}
