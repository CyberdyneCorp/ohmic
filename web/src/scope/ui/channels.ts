/** One module for each channel, and the choice of more. */

import type { Waveform } from "../../contracts";
import { h } from "../../dom";
import { engineering } from "../../units";
import { isSingle, type MathsOperation } from "../dsp/maths";
import type { Radix } from "../dsp/states";
import { parseBus, sourceOf } from "../model/bus";
import {
  added,
  type Channel,
  type Gain,
  gainFor,
  MOST_CHANNELS,
  turned,
} from "../model/channels";
import { sourceName, type Source } from "../model/curves";
import { nameOf } from "../model/scene";
import type { Desk } from "./desk";
import { action, choice, type Control, entry, group, toggle } from "./fields";
import { knob } from "./knob";

export function channelStrip(desk: Desk): Control {
  const { channels, view } = desk.scene();
  const modules = channels.map((channel) => channelModule(desk, channel, view === "time"));
  return {
    element: h("div", { class: "scope-channels" }, ...modules.map(({ element }) => element)),
    refresh: () => modules.forEach((control) => control.refresh()),
  };
}

export const moreChannels = (desk: Desk): Control[] => [
  signalChoice(desk),
  ...(desk.scene().view === "time" ? [busEntry(desk)] : []),
  mathsChoice(desk),
];

function setChannels(desk: Desk, channels: Channel[]): void {
  const { state, table } = desk.scene();
  desk.change({ channels: { ...state.channels, [table.key]: channels } });
}

function channelModule(desk: Desk, { id, source }: Channel, knobs: boolean): Control {
  const now = () => desk.scene().channels.find((channel) => channel.id === id);
  const name = sourceName(source, desk.scene().table.kind === "time" ? "t" : "x");
  const put = (part: Partial<Channel>) =>
    setChannels(
      desk,
      desk.scene().channels.map((channel) => (channel.id === id ? { ...channel, ...part } : channel)),
    );
  const title = h(
    "button",
    { class: "scope-channel-name", type: "button", title: `Switch ${name} on or off` },
    h("span", { class: "scope-channel-number", "aria-hidden": "true" }, String(id)),
    h("span", { class: "scope-trace" }, ...name.split(/(?<=\.)/).flatMap((part) => [part, h("wbr")])),
  );
  title.addEventListener("click", () => put({ on: !now()?.on }));
  const remove = h("button", { class: "scope-remove", type: "button" }, "×");
  remove.setAttribute("aria-label", `Remove ${name}`);
  remove.addEventListener("click", () =>
    setChannels(
      desk,
      desk.scene().channels.filter((channel) => channel.id !== id),
    ),
  );
  const controls = [
    ...(source.kind === "bus" ? [busControls(desk, name, now, put)] : []),
    ...(knobs ? gainKnobs(desk, name, now, (gain) => put({ gain })) : []),
  ];
  const element = h(
    "div",
    { class: "scope-channel", "data-channel": id, role: "group", "aria-label": `Channel ${id}` },
    h("div", { class: "scope-channel-head" }, title, remove),
    ...controls.map((control) => control.element),
  );
  return {
    element,
    refresh() {
      title.setAttribute("aria-pressed", String(now()?.on ?? false));
      controls.forEach((control) => control.refresh());
    },
  };
}

const RADIXES: [Radix, string][] = [
  ["hexadecimal", "Hexadecimal"],
  ["unsigned", "Unsigned"],
  ["signed", "Signed"],
  ["binary", "Binary"],
];

/** How the values of a bus are written, and whether its bits show below it. */
function busControls(
  desk: Desk,
  name: string,
  now: () => Channel | undefined,
  put: (part: Partial<Channel>) => void,
): Control {
  const isTime = () => desk.scene().view === "time";
  const radix = choice({
    label: "Values",
    options: RADIXES,
    get: () => now()?.radix ?? "hexadecimal",
    set: (radix) => put({ radix }),
    enabled: isTime,
  });
  radix.element.querySelector("select")!.setAttribute("aria-label", `Values of ${name}`);
  const bits = toggle({
    text: "Bits",
    get: () => now()?.open ?? false,
    set: (open) => put({ open }),
    enabled: isTime,
  });
  bits.element.setAttribute("aria-label", `Bits of ${name}`);
  return {
    element: h("div", { class: "scope-channel-bus" }, radix.element, bits.element),
    refresh: () => [radix, bits].forEach((control) => control.refresh()),
  };
}

function gainKnobs(
  desk: Desk,
  name: string,
  now: () => Channel | undefined,
  put: (gain: Gain) => void,
): Control[] {
  const gain = () => now()?.gain ?? gainFor([0, 1]);
  const unit = () => {
    const channel = now();
    return (channel && desk.scene().curve.values(channel.source)?.unit) ?? "";
  };
  const scale = knob({
    label: "Per division",
    turn: (direction) => put(turned(gain(), direction)),
    value: () => gain().perDivision,
    text: () => engineering(gain().perDivision, unit(), 3),
  });
  const position = knob({
    label: "Position",
    turn(direction) {
      // Zero comes back exactly after turning there and back.
      const place = Math.round((gain().position + direction * 0.2) * 1e6) / 1e6;
      put({ ...gain(), automatic: false, position: place });
    },
    value: () => gain().position,
    text: () => `${Number(gain().position.toFixed(1))} div`,
  });
  for (const [control, what] of [[scale, "Scale per division"], [position, "Position"]] as const) {
    control.element.querySelector("[role=slider]")?.setAttribute("aria-label", `${what} of ${name}`);
  }
  const element = h("div", { class: "scope-channel-knobs" }, scale.element, position.element);
  return [{ element, refresh: () => [scale, position].forEach((control) => control.refresh()) }];
}

function signalChoice(desk: Desk): Control {
  const { channels, table } = desk.scene();
  const used = new Set(channels.map((channel) => nameOf(desk.scene(), channel)));
  const buses = table.buses.map((bus) => [bus.name, `${bus.name}, ${bus.bits.length} bits`, sourceOf(bus)] as const);
  const signals = table.signals.map(({ name }) => [name, name, { kind: "signal", name } as Source] as const);
  const free = [...buses, ...signals].filter(([name]) => !used.has(name));
  return choice({
    label: "Add a channel",
    options: [["", "Choose a signal"], ...free.map(([name, text]) => [name, text] as const)],
    get: () => "",
    set(chosen) {
      const source = free.find(([name]) => name === chosen)?.[2];
      if (source) setChannels(desk, added(desk.scene().channels, source));
    },
    enabled: () => free.length > 0 && desk.scene().channels.length < MOST_CHANNELS,
  });
}

/** What was typed last. It stays while other controls are made again. */
let written = "";

/** Groups signals to a bus. */
function busEntry(desk: Desk): Control {
  return group("Bus of your own", [
    entry({
      label: "Bits, the highest first",
      example: "d[7:0]  or  sum=c,s1,s0",
      action: "Show",
      get: () => written,
      set: (text) => (written = text),
      enter(text) {
        const { channels, table } = desk.scene();
        if (channels.length >= MOST_CHANNELS) return `All ${MOST_CHANNELS} channels are in use. Remove one first.`;
        const source = parseBus(text, table.signals);
        if (typeof source === "string") return source;
        if (channels.some((channel) => sourceName(channel.source) === source.name)) {
          return `A channel is called “${source.name}” already. Write another name and = in front.`;
        }
        const isTaken = ({ name }: Waveform) => [source.name, `v(${source.name})`].includes(name);
        if (table.signals.some(isTaken)) {
          return `A signal is called “${source.name}” already. Write another name and = in front.`;
        }
        written = "";
        setChannels(desk, added(channels, source));
        return null;
      },
    }),
  ]);
}

const OPERATIONS: [MathsOperation, string][] = [
  ["difference", "A − B"],
  ["sum", "A + B"],
  ["product", "A × B"],
  ["ratio", "A ÷ B"],
  ["derivative", "Derivative of A"],
  ["integral", "Integral of A"],
];

/** The latest choice stays for the next channel. */
const draft: { operation: MathsOperation; a: string; b: string } = {
  operation: "difference",
  a: "",
  b: "",
};

function mathsChoice(desk: Desk): Control {
  const { table, channels, shown } = desk.scene();
  const names = table.signals.map(({ name }) => name);
  const known = (name: string, otherwise: number) => {
    const source = shown[otherwise]?.source;
    const usual = source?.kind === "signal" ? source.name : names[otherwise];
    return names.includes(name) ? name : (usual ?? names[0] ?? "");
  };
  Object.assign(draft, { a: known(draft.a, 0), b: known(draft.b, 1) });
  const operand = (key: "a" | "b") =>
    choice({
      label: key.toUpperCase(),
      options: names.map((name) => [name, name] as const),
      get: () => draft[key],
      set(name) {
        draft[key] = name;
        refresh();
      },
      enabled: () => key === "a" || !isSingle(draft.operation),
    });
  // Over frequencies, slopes and areas of a response have no use here.
  const useful = OPERATIONS.filter(([name]) => !["response", "ports"].includes(table.kind) || !isSingle(name));
  const controls = [
    choice({
      label: "Maths",
      options: useful,
      get: () => draft.operation,
      set(operation) {
        draft.operation = operation;
        refresh();
      },
    }),
    operand("a"),
    operand("b"),
    action(
      "Add",
      () => {
        const source: Source = { kind: "maths", ...draft };
        const same = channels.some((channel) => sourceName(channel.source) === sourceName(source));
        if (!same) setChannels(desk, added(desk.scene().channels, source));
      },
      () => desk.scene().channels.length < MOST_CHANNELS,
    ),
  ];
  const all = group("Maths channel", controls);
  function refresh(): void {
    all.refresh();
  }
  return all;
}
