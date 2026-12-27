/** One module for each channel, and the choice of more. */

import { h } from "../../dom";
import { engineering } from "../../units";
import { isSingle, type MathsOperation } from "../dsp/maths";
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
import { action, choice, type Control, group } from "./fields";
import { knob } from "./knob";

export function channelStrip(desk: Desk): Control {
  const { channels, view } = desk.scene();
  const modules = channels.map((channel) => channelModule(desk, channel, view === "time"));
  return {
    element: h("div", { class: "scope-channels" }, ...modules.map(({ element }) => element)),
    refresh: () => modules.forEach((control) => control.refresh()),
  };
}

export const moreChannels = (desk: Desk): Control[] => [signalChoice(desk), mathsChoice(desk)];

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
    h("span", { class: "scope-trace" }, name),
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
  const controls = knobs ? gainKnobs(desk, name, now, (gain) => put({ gain })) : [];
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
  const free = table.signals.filter(({ name }) => !used.has(name));
  const options = [["", "Choose a signal"], ...free.map(({ name }) => [name, name])];
  return choice({
    label: "Add a channel",
    options: options as [string, string][],
    get: () => "",
    set: (name) => name && setChannels(desk, added(desk.scene().channels, { kind: "signal", name })),
    enabled: () => free.length > 0 && desk.scene().channels.length < MOST_CHANNELS,
  });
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
