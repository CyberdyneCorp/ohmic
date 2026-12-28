/** Schematics and the components that they are made of. */

/** Grows when saved schematics need a conversion, or have what older pages cannot read. */
export const SCHEMATIC_VERSION = 3;

/** Places are whole numbers of grid steps. x goes right, y goes down. */
export interface GridPoint {
  x: number;
  y: number;
}

export type Rotation = 0 | 90 | 180 | 270;

export type ComponentKind =
  | "ground"
  | "label"
  | "resistor"
  | "potentiometer"
  | "capacitor"
  | "inductor"
  | "transformer"
  | "voltage-source"
  | "current-source"
  | "switch"
  | "diode"
  | "zener"
  | "led"
  | "npn"
  | "pnp"
  | "nmos"
  | "pmos"
  | "nmos-body"
  | "pmos-body"
  | "njf"
  | "pjf"
  | "opamp"
  | "inverter"
  | "buffer"
  | "and"
  | "nand"
  | "or"
  | "nor"
  | "xor"
  | "flipflop"
  | "module"
  | "block"
  | "voltage-probe"
  | "current-probe";

export interface SchematicComponent {
  /** Unique within the document, and stable while it is edited. */
  id: string;
  kind: ComponentKind;
  /** The name in the netlist, such as `R1`; the node name of a label. */
  name: string;
  at: GridPoint;
  /** Clockwise, after mirroring. */
  rotation: Rotation;
  /** Left and right exchanged. */
  mirrored: boolean;
  /** Text as typed, such as `4.7k`, by `ParameterDefinition.key`. */
  values: Record<string, string>;
}

/** A straight, horizontal or vertical piece of wire. */
export interface SchematicWire {
  id: string;
  from: GridPoint;
  to: GridPoint;
}

/** A slider for a value of a component, or for a `.param` of the statements. */
export interface SchematicSlider {
  /** `SchematicComponent.id`, or `null` for a `.param`. */
  component: string | null;
  /** `ParameterDefinition.key`, or the name of the `.param` in lower case. */
  key: string;
  low: number;
  high: number;
  /** Whether equal ways multiply the value by equal factors. */
  log: boolean;
  /**
   * From one position to the next. On a logarithmic scale it is how many preferred values
   * a decade has, such as 24. 0 stands for as fine as three digits.
   */
  step: number;
}

/** What is saved and shared. It holds plain data only. */
export interface SchematicDocument {
  version: typeof SCHEMATIC_VERSION;
  title: string;
  components: SchematicComponent[];
  wires: SchematicWire[];
  /** Statements that follow the elements, such as `.tran 1u 1m`. */
  directives: string;
  /** In the order in which they are shown. */
  sliders?: SchematicSlider[];
}

export function emptySchematic(): SchematicDocument {
  return {
    version: SCHEMATIC_VERSION,
    title: "Untitled circuit",
    components: [],
    wires: [],
    directives: "",
  };
}

export type ComponentGroup =
  | "wiring"
  | "passive"
  | "sources"
  | "semiconductors"
  | "amplifiers"
  | "logic"
  | "blocks";

export interface ParameterDefinition {
  key: string;
  label: string;
  unit: string;
  initial: string;
  /** Given when the value is one of a few. */
  choices?: string[];
}

export interface PinDefinition {
  /** Such as `anode`; unique within the component. */
  name: string;
  /** From the place of the component, before it is mirrored and turned. */
  at: GridPoint;
  /** How many bits it stands for, if it is the pin of a bus. */
  width?: number;
}

/** One kind of component. The catalogue lists every `ComponentKind` once. */
export interface ComponentDefinition {
  kind: ComponentKind;
  group: ComponentGroup;
  /** Such as `Resistor`. */
  title: string;
  /** The letter that names in the netlist start with, or an empty text. */
  prefix: string;
  /** In the order of the netlist statement. Those of `block` and `verilog` depend on the values. */
  pins: PinDefinition[];
  parameters: ParameterDefinition[];
}

export type ComponentCatalogue = readonly ComponentDefinition[];

/** A netlist that a schematic became. */
export interface GeneratedNetlist {
  text: string;
  /** What the text reads: the modules of digital parts, by the name of the file. */
  files: Record<string, string>;
  /** The node name at every pin, by `SchematicComponent.id` and pin name. For a bus, it is the name without the numbers of the bits. */
  nodes: Record<string, Record<string, string>>;
  /** What each line of the text comes from, by `SchematicComponent.id`; `null` for the others. */
  origins: (string | null)[];
  /** What is wrong with the drawing, such as an open pin. */
  problems: SchematicProblem[];
}

export interface SchematicProblem {
  severity: "error" | "warning";
  message: string;
  /** What to mark in the drawing. */
  component: string | null;
  /** The pin of `component` that it concerns, if it is only one. */
  pin?: string;
}
