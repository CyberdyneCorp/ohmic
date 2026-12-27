/** What the browser keeps between visits. Storage can be full, or forbidden. */

const PREFIX = "ohmic.";

export function load(name: string): unknown {
  try {
    const text = localStorage.getItem(PREFIX + name);
    return text === null ? null : JSON.parse(text);
  } catch {
    return null;
  }
}

/** The same, and forgets it. */
export function take(name: string): unknown {
  const value = load(name);
  try {
    localStorage.removeItem(PREFIX + name);
  } catch {
    // Then there was nothing to forget either.
  }
  return value;
}

/** Whether it was kept. */
export function save(name: string, value: unknown): boolean {
  try {
    localStorage.setItem(PREFIX + name, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}
