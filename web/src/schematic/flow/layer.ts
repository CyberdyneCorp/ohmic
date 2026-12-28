/** Draws the moving picture on one canvas over the sheet. */

import { Row, speedOf, strengthOf } from "../../charges";
import type { GridPoint, SchematicWire } from "../../contracts";
import { h } from "../../dom";
import { findJunctions, isBus } from "../model/connectivity";
import { onWire } from "../model/geometry";
import type { Circuit } from "../model/netlist";
import type { Viewport } from "../view/viewport";
import { coloursOf, type FlowColours, rampOf, voltColour } from "./colours";
import type { Recording } from "./recording";
import type { Track } from "./tracks";

/** In grid steps. The wires of the sheet below are hidden meanwhile. */
const WIRE = 0.2;
const DOT = 0.26;
const CHARGE = 0.25;
const RIM = 0.09;

/** The wires of one node. */
interface Bundle {
  node: number;
  wires: SchematicWire[];
  junctions: GridPoint[];
}

/** A drawing with what moves on it. */
export class Scene {
  readonly bundles: Bundle[];
  readonly rows: Row[];
  readonly #tracks: Track[];
  readonly recording: Recording;
  /** Grid steps in a second on each track. */
  readonly speeds: Float64Array;

  constructor(
    circuit: Circuit,
    tracks: Track[],
    recording: Recording,
    nodes: readonly string[],
    before: Scene | null,
  ) {
    const junctions = findJunctions(circuit.document);
    // The bits of a bus have different voltages, so its wire stays as it is.
    this.bundles = circuit.nets.filter((net) => !isBus(net)).map((net) => ({
      node: nodes.indexOf(circuit.names.get(net) ?? ""),
      wires: net.wires,
      junctions: junctions.filter((point) => net.wires.some((wire) => onWire(wire, point))),
    }));
    // Wires that lead nowhere have no net, and look like ground.
    const known = new Set(circuit.nets.flatMap(({ wires }) => wires));
    const others = circuit.document.wires.filter((wire) => !known.has(wire));
    this.bundles.push({ node: -1, wires: others, junctions: [] });
    // The charges of tracks that are still there go on from where they were.
    const shares = new Map(before?.rows.map((row) => [keyOf(row), row.share]));
    this.#tracks = tracks;
    this.rows = tracks.map((track) => {
      const row = new Row(track);
      return new Row(track, shares.get(keyOf(row)) ?? 0);
    });
    this.recording = recording;
    this.speeds = new Float64Array(this.rows.length);
  }

  /** Goes to a time of the simulation, and moves the charges for some real seconds. */
  advance(time: number, seconds: number, power: number): void {
    const { recording, speeds } = this;
    recording.read(time);
    this.rows.forEach((row, index) => {
      let current = 0;
      for (const [pin, weight] of this.#tracks[index]!.weights) current += weight * recording.currents[pin]!;
      const speed = speedOf(current, recording.reference, power);
      // The mean of the speeds at both ends of the frame, for even motion.
      row.move(((speed + speeds[index]!) / 2) * seconds);
      speeds[index] = speed;
    });
  }
}

const keyOf = ({ line: { path, length } }: Row): string => {
  const [first, second] = path;
  return [first?.x, first?.y, second?.x, second?.y, length.toFixed(3)].join(" ");
};

export class Layer {
  readonly element = h("canvas", { class: "sch-flow", "aria-hidden": "true", hidden: true });
  #colours: FlowColours | null = null;

  /** Colours are read again, for the other theme. */
  forgetColours(): void {
    this.#colours = null;
  }

  /** From the lowest to the highest voltage of a scene. */
  ramp({ recording }: Scene): string[] {
    return rampOf(this.#read(), recording.volts);
  }

  #read(): FlowColours {
    return (this.#colours ??= coloursOf(this.element));
  }

  hide(): void {
    this.element.hidden = true;
  }

  draw(scene: Scene, { x, y, scale }: Viewport["transform"], size: { width: number; height: number }): void {
    const context = this.element.getContext("2d");
    if (!context) return;
    this.element.hidden = false;
    const ratio = Math.min(devicePixelRatio || 1, 3);
    const [width, height] = [Math.round(size.width * ratio), Math.round(size.height * ratio)];
    if (this.element.width !== width) this.element.width = width;
    if (this.element.height !== height) this.element.height = height;
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.clearRect(0, 0, width, height);
    context.setTransform(scale * ratio, 0, 0, scale * ratio, x * ratio, y * ratio);
    const colours = this.#read();
    drawWires(context, scene, colours);
    drawCharges(context, scene, colours);
  }
}

function drawWires(context: CanvasRenderingContext2D, { bundles, recording }: Scene, colours: FlowColours): void {
  const [low, high] = recording.volts;
  const most = Math.max(-low, high);
  context.lineWidth = WIRE;
  context.lineCap = "round";
  for (const { node, wires, junctions } of bundles) {
    if (wires.length === 0) continue;
    const colour = voltColour(colours, recording.voltages[node] ?? 0, most);
    context.beginPath();
    for (const { from, to } of wires) {
      context.moveTo(from.x, from.y);
      context.lineTo(to.x, to.y);
    }
    context.strokeStyle = colour;
    context.stroke();
    if (junctions.length === 0) continue;
    context.beginPath();
    for (const { x, y } of junctions) circle(context, x, y, DOT);
    context.fillStyle = colour;
    context.fill();
  }
}

function drawCharges(context: CanvasRenderingContext2D, { rows, speeds }: Scene, { charge, edge }: FlowColours): void {
  context.fillStyle = charge;
  context.strokeStyle = edge;
  context.lineWidth = RIM;
  rows.forEach((row, index) => {
    context.globalAlpha = strengthOf(speeds[index]!);
    context.beginPath();
    row.place((x, y, size) => circle(context, x, y, CHARGE * size));
    context.fill();
    context.stroke();
  });
  context.globalAlpha = 1;
}

function circle(context: CanvasRenderingContext2D, x: number, y: number, radius: number): void {
  context.moveTo(x + radius, y);
  context.arc(x, y, radius, 0, 2 * Math.PI);
}
