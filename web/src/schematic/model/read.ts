/** Reads saved drawings, which may be damaged or made by somebody else. */

import type {
  GridPoint,
  Rotation,
  SchematicComponent,
  SchematicDocument,
  SchematicSlider,
  SchematicWire,
} from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";
import { definitionOf, isKind } from "./catalogue";
import type { Fragment } from "./edit";
import { isSame, MOST_SLIDERS, mistakeInRange, ROWS, withSliders } from "./sliders";
import { isExpression, parseNumber } from "./values";
import { freshIds, tidyWires } from "./wires";

/** Versions 2 and 3 added kinds and values, so what the older ones have did not change. */
const READABLE: readonly unknown[] = [1, 2, SCHEMATIC_VERSION];
const LIMITS = {
  components: 20_000,
  wires: 40_000,
  sliders: 1_000,
  /** Netlists have long waveforms, and models and subcircuits stand among the directives. */
  text: 1_000_000,
  name: 200,
  place: 10_000,
};

export class ReadError extends Error {}

export function readSchematic(data: unknown): SchematicDocument {
  const { version, title, directives, sliders, ...rest } = record(data, "The file");
  if (!READABLE.includes(version)) {
    throw new ReadError(`This drawing has version ${String(version)}, which is not known here`);
  }
  const document: SchematicDocument = {
    version: SCHEMATIC_VERSION,
    title: text(title ?? "", "The title", LIMITS.text),
    ...readFragment(rest),
    directives: text(directives ?? "", "The analysis text", LIMITS.text),
  };
  return sliders === undefined ? document : withSliders(document, readSliders(sliders, document));
}

export function parseSchematic(json: string): SchematicDocument {
  let data: unknown;
  try {
    data = JSON.parse(json);
  } catch {
    throw new ReadError("The file is not a saved drawing");
  }
  return readSchematic(data);
}

/** Components and wires alone, as the clipboard has them. */
export function readFragment(data: unknown): Fragment {
  const { components, wires } = record(data, "The drawing");
  const parts = list(components, "components", LIMITS.components).map(readComponent);
  const pieces = list(wires, "wires", LIMITS.wires).map(readWire);
  const wireIds = freshIds("w", pieces.length, []);
  return {
    components: withOwnIds(parts),
    wires: tidyWires(pieces.map((piece, index) => ({ ...piece, id: wireIds[index] ?? "" }))),
  };
}

/** One for a part that is not there, or a second one for the same value, does no harm and is left out. */
function readSliders(data: unknown, { components }: Fragment): SchematicSlider[] {
  const ids = new Set(components.map(({ id }) => id));
  const sliders = list(data, "sliders", LIMITS.sliders).map(readSlider);
  return sliders
    .filter(({ component }) => component === null || ids.has(component))
    .filter((slider, index, all) => all.findIndex((other) => isSame(slider, other)) === index)
    .slice(0, MOST_SLIDERS);
}

function readSlider(data: unknown): SchematicSlider {
  const { component, key, low, high, log, step } = record(data, "A slider");
  const isNumbers = [low, high, step].every((value) => typeof value === "number");
  const slider = {
    component: component === null ? null : text(component, "The part of a slider", LIMITS.name),
    key: text(key, "The value of a slider", LIMITS.name),
    ...{ low: low as number, high: high as number, log: log === true, step: step as number },
  };
  if (!isNumbers || mistakeInRange(slider)) throw new ReadError("A slider has a range that makes no sense");
  if (slider.log && ![0, ...ROWS].includes(slider.step)) throw new ReadError("A slider has unknown steps");
  return slider;
}

function withOwnIds(components: SchematicComponent[]): SchematicComponent[] {
  const ids = new Set(components.map(({ id }) => id));
  if (ids.size === components.length) return components;
  const fresh = freshIds("c", components.length, []);
  return components.map((component, index) => ({ ...component, id: fresh[index] ?? "" }));
}

function readComponent(data: unknown): SchematicComponent {
  const { id, kind, name, at, rotation, mirrored, values } = record(data, "A component");
  if (!isKind(kind)) throw new ReadError(`There is no component of kind ${String(kind)}`);
  const given = Object.entries(record(values ?? {}, "The values"));
  const known = new Set(definitionOf(kind).parameters.map(({ key }) => key));
  return withWaveform({
    id: text(id, "An id", LIMITS.name),
    kind,
    name: text(name, "A name", LIMITS.name),
    at: readPoint(at),
    rotation: readRotation(rotation ?? 0),
    mirrored: mirrored === true,
    values: Object.fromEntries(
      given.map(([key, value]) => {
        if (!known.has(key)) throw new ReadError(`A ${kind} has no value called ${key}`);
        return [key, text(value, "A value", LIMITS.text)];
      }),
    ),
  });
}

/** `value` of a source may hold a whole waveform, such as `sin(0 1 1k)`. */
export function withWaveform(component: SchematicComponent): SchematicComponent {
  const { value, wave } = component.values;
  const isSource = component.kind.endsWith("source");
  if (!isSource || wave !== undefined || value === undefined) return component;
  if (parseNumber(value) !== null || isExpression(value)) return component;
  const { value: _moved, ...values } = component.values;
  return { ...component, values: { ...values, wave: "custom", custom: value } };
}

function readWire(data: unknown): Omit<SchematicWire, "id"> {
  const wire = record(data, "A wire");
  const [from, to] = [readPoint(wire["from"]), readPoint(wire["to"])];
  if (from.x !== to.x && from.y !== to.y) throw new ReadError("A wire is not straight");
  return { from, to };
}

function readPoint(data: unknown): GridPoint {
  const { x, y } = record(data, "A place");
  const isPlace = (value: unknown): value is number =>
    Number.isInteger(value) && Math.abs(value as number) <= LIMITS.place;
  if (!isPlace(x) || !isPlace(y)) throw new ReadError("A place is not on the grid");
  return { x, y };
}

function readRotation(data: unknown): Rotation {
  if (data === 0 || data === 90 || data === 180 || data === 270) return data;
  throw new ReadError("A component is not turned by a quarter");
}

function record(data: unknown, what: string): Record<string, unknown> {
  if (typeof data === "object" && data !== null && !Array.isArray(data)) {
    return data as Record<string, unknown>;
  }
  throw new ReadError(`${what} is damaged`);
}

function list(data: unknown, what: string, limit: number): unknown[] {
  if (!Array.isArray(data)) throw new ReadError(`The drawing has no ${what}`);
  if (data.length > limit) throw new ReadError(`The drawing has more than ${limit} ${what}`);
  return data;
}

function text(data: unknown, what: string, limit: number): string {
  if (typeof data !== "string") throw new ReadError(`${what} is not text`);
  if (data.length > limit) throw new ReadError(`${what} is too long`);
  return data;
}
