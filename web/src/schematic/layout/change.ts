/**
 * Changes a drawing so that it shows another circuit that is much the same: new
 * parts go near what they are connected to, and only the nets that changed get
 * new wires.
 */

import type { SchematicComponent, SchematicDocument } from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";
import { pinsOf, samePoint } from "../model/geometry";
import { measuredBy } from "../model/netlist";
import { carriedSliders } from "../model/sliders";
import { tidyWires } from "../model/wires";
import { ofTag } from "./compose";
import { keep, matchParts } from "./keep";
import { namesToLabel } from "./labelled";
import { placeFor } from "./newcomer";
import { netsOfParts } from "./nets";
import { type Plan, type Probe, probedPins } from "./plan";
import { type Joined, joinStrands } from "./rejoin";
import { Scene } from "./scene";
import { pointsOn, type Tag, Tagger } from "./tags";

type PinProbe = Extract<Probe, { pin: string }>;

/** The changed drawing, or `null` if it has too little in common with the circuit. */
export function changeDrawing(plan: Plan, old: SchematicDocument): SchematicDocument | null {
  const matches = matchParts(plan, old);
  if (!matches) return null;
  const kept = keep(plan, old, matches);
  const scene = new Scene(plan, kept, netsOfParts(plan.parts));
  const parts = plan.parts.map(
    (part, index) => kept.parts[index] ?? scene.add(part, placeFor(part, scene, probedPins(plan, part))),
  );
  const joined = joinStrands(scene, namesToLabel(plan.parts, []));
  const tagger = new Tagger(scene.hard, scene.soft, scene.points, joined.strands);
  const add = (tag: Tag | null): SchematicComponent[] => {
    scene.pieces.push(...(tag?.stub ?? []));
    return tag ? [ofTag(tag)] : [];
  };
  const names = joined.unnamed.flatMap((strand) =>
    add(scene.nets.isGround(strand.name) ? tagger.addGround(strand) : tagger.addLabel(strand, 0)),
  );
  const marks = [...scene.marks.filter(({ kind }) => !kind.endsWith("probe")), ...names];
  const probes = plan.probes.flatMap(
    (probe) => keptProbe(probe, plan, scene, joined, parts) ?? add(newProbe(probe, plan, joined, parts, tagger)),
  );
  return carriedSliders(documentOf(plan, [...parts, ...marks, ...probes], scene.pieces), old);
}

const pinPlace = ({ part, pin }: PinProbe, { parts }: Plan, components: SchematicComponent[]) => {
  const component = components[parts.indexOf(part)];
  const at = component && pinsOf(component).find((one) => one.pin === pin)?.at;
  return at ? { component, at } : null;
};

/** The probe of the old drawing that shows the same signal. */
function keptProbe(
  probe: Probe,
  plan: Plan,
  { marks }: Scene,
  { strands }: Joined,
  components: SchematicComponent[],
): SchematicComponent | undefined {
  if ("node" in probe) {
    const own = strands.filter(({ name }) => name === probe.node);
    const places = own.flatMap(({ pins, pieces }) => [...pins, ...pieces.flatMap(pointsOn)]);
    return marks.find(({ kind, at }) => kind === "voltage-probe" && places.some((one) => samePoint(one, at)));
  }
  const place = pinPlace(probe, plan, components);
  return marks.find(({ kind, at }) => kind === "current-probe" && place && samePoint(place.at, at));
}

function newProbe(
  probe: Probe,
  plan: Plan,
  { strands }: Joined,
  components: SchematicComponent[],
  tagger: Tagger,
): Tag | null {
  if ("node" in probe) {
    const strand = strands.find(({ name }) => name === probe.node);
    return strand ? tagger.addVoltageProbe(strand, probe) : null;
  }
  const place = pinPlace(probe, plan, components);
  if (!place) return null;
  return tagger.addCurrentProbe(place.at, measuredBy(place.component, probe.pin).signal, probe);
}

/** Gives ids to what is new. */
function documentOf(
  { title, directives }: Plan,
  components: SchematicComponent[],
  pieces: Scene["pieces"],
): SchematicDocument {
  const isOld = (piece: object): piece is SchematicDocument["wires"][number] => "id" in piece;
  const taken = new Set([...components, ...pieces.filter(isOld)].map(({ id }) => id));
  let number = 0;
  const fresh = (letter: string): string => {
    do number++;
    while (taken.has(`${letter}${number}`));
    return `${letter}${number}`;
  };
  return {
    ...{ version: SCHEMATIC_VERSION, title, directives },
    components: components.map((one) => (one.id === "" ? { ...one, id: fresh("c") } : one)),
    wires: tidyWires(pieces.map((piece) => (isOld(piece) ? piece : { ...piece, id: fresh("w") }))),
  };
}
