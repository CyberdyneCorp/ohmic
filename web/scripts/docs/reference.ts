/**
 * The reference pages: Markdown made from what the netlist editor knows about
 * statements, elements and models, so that both always say the same.
 */

import {
  COMMANDS,
  type CommandReference,
  ELSEWHERE,
  OPTIONS,
  WITHOUT_EFFECT,
} from "../../src/editor/reference/commands.ts";
import {
  type ElementReference,
  ELEMENTS,
  SOURCE_WORDS,
  WAVEFORMS,
} from "../../src/editor/reference/elements.ts";
import { CONSTANTS, FUNCTIONS, RANDOM_FUNCTIONS } from "../../src/editor/reference/functions.ts";
import { CODE_MODELS, DEVICE_MODELS, MODELS, type ModelReference } from "../../src/editor/reference/models.ts";
import { type LanguageReference, type Level, SYSTEM_VERILOG } from "../../src/editor/reference/systemverilog.ts";
import { VERILOG_A } from "../../src/editor/reference/veriloga.ts";
import { slug } from "../../src/docs/slug.ts";
import { ANALYSES, stage } from "../../src/site/demos/analyses.ts";
import { encodeCircuit } from "../../src/site/simulator/link.ts";
import { SITE } from "./address.ts";

export interface ReferenceSource {
  /** The page is `reference/<name>`, or `reference` for an empty name. */
  name: string;
  /** In the navigation. */
  short: string;
  markdown: string;
}

/** Text of the reference as Markdown, where none of its letters is a mark. */
const prose = (text: string) => text.replace(/[\\`*_|<>[\]~]/g, "\\$&");
/** Code in a cell of a table, or in a line. */
const code = (text: string) => (text === "" ? "" : `\`${text.replaceAll("|", "\\|")}\``);
const block = (text: string) => `\`\`\`spice\n${text}\n\`\`\``;

function table(head: string[], rows: string[][]): string {
  const line = (cells: string[]) => `| ${cells.join(" | ")} |`;
  return [line(head), line(head.map(() => "---")), ...rows.map(line)].join("\n");
}

const page = (...parts: string[]) => `${parts.filter(Boolean).join("\n\n")}\n`;

/** Where the guide says more about a statement, an element or a model. */
const GUIDE: Record<string, string> = {
  ".op": "analyses.md",
  ".dc": "analyses.md",
  ".tran": "analyses.md",
  ".ac": "analyses.md",
  ".noise": "analyses.md",
  ".tf": "analyses.md#transfer-function",
  ".sens": "analyses.md#sensitivity",
  ".pz": "analyses.md#poles-and-zeros",
  ".sp": "analyses.md#s-parameters",
  ".disto": "analyses.md#distortion",
  ".stb": "analyses.md#loop-gain",
  ".pss": "analyses.md#shooting",
  ".hb": "analyses.md#harmonic-balance-are-there-enough-harmonics",
  ".step": "analyses.md#sweeping-a-value",
  ".meas": "analyses.md#measurements",
  ".four": "analyses.md#harmonics",
  ".save": "analyses.md#choosing-what-to-keep",
  ".print": "analyses.md#choosing-what-to-keep",
  ".plot": "analyses.md#choosing-what-to-keep",
  ".options": "accuracy.md",
  ".param": "netlist.md#numbers-and-expressions",
  ".func": "netlist.md#definitions",
  ".subckt": "netlist.md#definitions",
  ".model": "netlist.md#models",
  ".control": "scripts.md",
  ".hdl": "verilog-a.md",
  t: "netlist.md#transmission-lines",
  o: "netlist.md#transmission-lines",
  u: "netlist.md#transmission-lines",
  m: "netlist.md#bsim3-and-bsim4",
  a: "mixed-signal.md",
  n: "verilog-a.md",
  nmos: "netlist.md#mos-levels-1-to-3-and-9",
  "nmos 6": "netlist.md#mos-level-6",
  "npn 4": "netlist.md#vbic",
  "njf 2": "netlist.md#jfets-of-level-2",
  vdmos: "netlist.md#power-mosfets",
  ltra: "netlist.md#transmission-lines",
  urc: "netlist.md#transmission-lines",
};

const more = (key: string) => (GUIDE[key] ? `[More in the guide](../guide/${GUIDE[key]})` : "");

function commandSection(command: CommandReference, example = ""): string {
  const { name, aliases, syntax, summary } = command;
  const others = aliases.map((alias) => code(`.${alias}`)).join(", ");
  return page(
    `## .${name}`,
    block(syntax),
    prose(summary),
    others && `Also written ${others}.`,
    [more(`.${name}`), example].filter(Boolean).join(" · "),
  );
}

async function analyses(): Promise<string> {
  const examples = new Map(
    await Promise.all(
      ANALYSES.map(async ({ id, statements }): Promise<[string, string]> => {
        const circuit = await encodeCircuit({ kind: "netlist", netlist: { text: stage(statements), files: {} } });
        return [id, `[Try .${id} on a transistor stage](${SITE}#/simulator?circuit=${circuit})`];
      }),
    ),
  );
  return page(
    "# Analyses",
    "An analysis is a question about the circuit. A netlist can ask several, and each statement below asks one. Without any, there is nothing to run.",
    ...COMMANDS.filter(({ group }) => group === "Analyses").map((one) => commandSection(one, examples.get(one.name))),
  );
}

function statements(): string {
  const groups = ["Results", "Definitions", "Files", "Settings"] as const;
  const all = [...COMMANDS, ...ELSEWHERE];
  const rows = groups.map((group) => [
    group,
    all
      .filter((one) => one.group === group)
      .map(({ name }) => `[.${name}](#${slug(name)})`)
      .join(" "),
  ]);
  return page(
    "# Statements",
    "A statement starts with a dot. Those that ask for a computation are under [analyses](analyses.md). Case does not matter.",
    table(["For", "Statements"], rows),
    ...groups.flatMap((group) => all.filter((one) => one.group === group)).map((one) => commandSection(one)),
    "## Statements without effect",
    `These are read and give a warning: ${[...WITHOUT_EFFECT].map((name) => code(`.${name}`)).join(", ")}.`,
  );
}

/** Models that completion does not offer, because their elements are written in another way or belong to PSpice. */
const RARE_MODELS: Record<string, string[]> = { m: ["vdmos"], s: ["vswitch"], w: ["iswitch"] };

/** Links to the models that an element of this letter can name. */
function modelLinks({ letter, models }: ElementReference): string {
  const types = [...models, ...(RARE_MODELS[letter] ?? [])];
  const fitting = MODELS.filter((model) => model.types.some((type) => types.includes(type)));
  return fitting.map(({ title }) => `[${prose(title)}](models.md#${slug(title)})`).join(", ");
}

function elementSection(element: ElementReference): string {
  const { letter, title, syntax, summary, parameters } = element;
  const models = letter === "a" ? "[All models of `A` elements](code-models.md)" : modelLinks(element);
  return page(
    `## ${title}`,
    // Some elements have two forms.
    block(syntax.split("  or  ").join("\n")),
    prose(summary),
    parameters.length > 0 ? `**Parameters:** ${parameters.map((name) => code(`${name}=`)).join(" ")}` : "",
    models && `**Models:** ${models}`,
    more(letter),
  );
}

function elements(): string {
  const all = [...ELEMENTS].sort((a, b) => a.letter.localeCompare(b.letter));
  const rows = all.map(({ letter, title }) => [`**${letter.toUpperCase()}**`, `[${title}](#${slug(title)})`]);
  return page(
    "# Elements",
    "The first letter of a name says what an element is: `R1` is a resistor, `Q3` a bipolar transistor. Square brackets mark what can be left out.",
    table(["Letter", "Element"], rows),
    ...all.map(elementSection),
  );
}

const sources = () =>
  page(
    "# Sources and waveforms",
    "A voltage source `V` or a current source `I` has a value at rest, a small signal for `.ac`, and a waveform for `.tran`. All three can stand on one line:",
    block("V1 in 0 dc 1 ac 1 sin(1 0.5 1k)"),
    "## Waveforms",
    table(["Written", "Gives"], WAVEFORMS.map(([, syntax, summary]) => [code(syntax), prose(summary)])),
    "All arguments, and when a waveform starts, are in the [guide](../guide/netlist.md#waveforms).",
    "## Other words",
    table(["Written", "Meaning"], SOURCE_WORDS.map(([, syntax, summary]) => [code(syntax), prose(summary)])),
    "The sources themselves are described under [elements](elements.md#voltage-source).",
  );

/** The types of a model, and the level that selects it if it is not the usual one. */
function typesOf({ types, levels = [] }: ModelReference): string {
  const level = levels.map((one) => code(`level=${one}`)).join(" or ");
  return types.map(code).join(" or ") + (level && ` with ${level}`);
}

function modelSection(model: ModelReference): string {
  const { types, levels: [level] = [], title, parameters } = model;
  const rows = parameters.map(({ name, aliases, initial, summary }) => [
    [name, ...aliases].map(code).join(", "),
    code(initial),
    prose(summary),
  ]);
  return page(
    `## ${title}`,
    `Type ${typesOf(model)}. ${types.map((type) => more(level ? `${type} ${level}` : type)).find(Boolean) ?? ""}`.trim(),
    table(["Parameter", "Default", "Meaning"], rows),
  );
}

const typeTable = (models: readonly ModelReference[]) =>
  table(
    ["Type", "Model"],
    models.map((model) => [typesOf(model), `[${prose(model.title)}](#${slug(model.title)})`]),
  );

const models = () =>
  page(
    "# Device models",
    "A `.model` card gives the numbers that many devices of one kind share. The element names the card, and the card names its type.",
    block("D1 in out fast\n.model fast d(is=1e-14 n=1.05 cjo=2p)"),
    "Several names in one row mean the same. Without a default, the parameter counts only when it is given.",
    "**BSIM3 and BSIM4**, the types `nmos` and `pmos` with `level=8`, `49`, `14` or `54`, have hundreds of parameters. They keep the names of the manuals from Berkeley and are not listed here. The [guide](../guide/netlist.md#bsim3-and-bsim4) says which versions and switches work.",
    typeTable(DEVICE_MODELS),
    ...DEVICE_MODELS.map(modelSection),
  );

const codeModels = () =>
  page(
    "# Digital parts and code models",
    "These are the models of `A` elements. Their ports, and what each one computes, are in the [guide](../guide/mixed-signal.md); this page lists their parameters.",
    typeTable(CODE_MODELS),
    ...CODE_MODELS.map(modelSection),
  );

const options = () =>
  page(
    "# Options",
    "`.options` changes how Ohmic computes, for the whole netlist:",
    block(".options reltol=1e-4 method=gear"),
    table(["Option", "Default", "Meaning"], OPTIONS.map(([name, initial, summary]) => [code(name), code(initial), prose(summary)])),
    "What the tolerances do to a result is in [accuracy and tolerances](../guide/accuracy.md). Other options of ngspice have no effect and give a warning.",
  );

function functions(): string {
  const rows = (all: [string, string, string][]) => all.map(([, syntax, summary]) => [code(syntax), prose(summary)]);
  return page(
    "# Functions",
    "An expression stands in braces and works wherever a number does. It can use the functions and constants below, parameters, and functions made with `.func`. Those of the source `B` can also read voltages and currents.",
    block(".param r=1k c={1/(2*pi*r*10k)}\nB1 out 0 v={limit(10*v(in), -5, 5)}"),
    table(["Function", "Value"], rows(FUNCTIONS)),
    "## Random values",
    table(["Function", "Value"], rows(RANDOM_FUNCTIONS)),
    "The same netlist gives the same values every time. The [guide](../guide/netlist.md#random-values) says how to get others.",
    "## Constants",
    table(["Name", "Value"], CONSTANTS.map(([name, summary]) => [code(name), prose(summary)])),
    "[Scripts](../guide/scripts.md#expressions) have functions of their own.",
  );
}

const LEVELS: Record<Level, string> = {
  file: "Outside of modules",
  module: "In modules",
  statement: "Statements",
  expression: "In expressions",
};

/** A template with the text of its places. */
const filled = (template: string) => template.replace(/\$\{([^{}]*)\}/g, "$1");

function languageSection({ words, syntax, summary, template }: LanguageReference): string {
  const example = filled(template);
  return page(
    `### ${words[0]}`,
    words.length > 1 ? `Also here: ${words.slice(1).map(code).join(", ")}.` : "",
    `\`\`\`verilog\n${syntax.split("  or  ").join("\n")}\n\`\`\``,
    prose(summary),
    example === syntax ? "" : `For example:\n\n\`\`\`verilog\n${example}\n\`\`\``,
  );
}

const systemVerilog = () =>
  page(
    "# SystemVerilog",
    "What files that end in `.sv` can have beside the statements of Verilog. The [guide](../guide/systemverilog.md) says how modules work in a netlist, and what does not work.",
    ...Object.entries(LEVELS).flatMap(([level, title]) => [
      `## ${title}`,
      ...SYSTEM_VERILOG.filter((one) => one.level === level).map(languageSection),
    ]),
  );

const verilogA = () =>
  page(
    "# Random functions of Verilog-A",
    "For analog code in `.va` and `.vams` files. The [guide](../guide/verilog-a.md#random-numbers) says where to draw such a number and what a seed is, and lists [what else](../guide/verilog-a.md#what-a-model-may-use) the language has.",
    "## In expressions",
    ...VERILOG_A.map(languageSection),
  );

const PAGES: [name: string, short: string, about: string, make: () => string | Promise<string>][] = [
  ["analyses", "Analyses", "What can be computed: operating point, waveforms, frequency response and more", analyses],
  ["statements", "Statements", "Everything else that starts with a dot", statements],
  ["elements", "Elements", "Every letter that starts an element, from A to X", elements],
  ["sources", "Sources and waveforms", "Pulses, sines and what else a source can do", sources],
  ["models", "Device models", "Parameters of diodes, transistors, switches and lines", models],
  ["code-models", "Code models", "Parameters of digital parts, bridges and analog blocks", codeModels],
  ["options", "Options", "Tolerances, iteration limits, integration and temperature", options],
  ["functions", "Functions", "What expressions can compute", functions],
  ["systemverilog", "SystemVerilog", "Types, processes and statements of modules in `.sv` files", systemVerilog],
  ["verilog-a", "Random functions of Verilog-A", "Distributions for analog code in `.va` and `.vams` files", verilogA],
];

const overview = () =>
  page(
    "# Reference",
    "Every statement, element, model, option and function that Ohmic knows, in short entries. The netlist editor of the simulator shows the same entries while you type. The [guide](../guide/README.md) explains how they work together.",
    table(["Page", "Holds"], PAGES.map(([name, short, about]) => [`[${short}](${name}.md)`, about])),
  );

export async function referenceSources(): Promise<ReferenceSource[]> {
  const pages = PAGES.map(async ([name, short, , make]) => ({ name, short, markdown: await make() }));
  return [{ name: "", short: "Overview", markdown: overview() }, ...(await Promise.all(pages))];
}
