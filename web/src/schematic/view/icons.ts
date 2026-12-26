/** Icons of the toolbar, drawn on 24 by 24 units. */

import { svg } from "../../dom";

const ICONS = {
  select: "M6 3.5L18.5 13L12.6 13.8L15.8 20L13.2 21.2L10.2 15L6 19Z",
  area: "M4 8V4H8M11 4H13M16 4H20V8M20 11V13M20 16V20H16M13 20H11M8 20H4V16M4 13V11",
  wire: "M4 18H12V6H20M4 16.2A1.8 1.8 0 1 0 4 19.8A1.8 1.8 0 1 0 4 16.2M20 4.2A1.8 1.8 0 1 0 20 7.8A1.8 1.8 0 1 0 20 4.2",
  undo: "M9 5L4 10L9 15M4.5 10H14A5.5 5.5 0 0 1 14 21H10",
  redo: "M15 5L20 10L15 15M19.5 10H10A5.5 5.5 0 0 0 10 21H14",
  rotate: "M19.5 12A7.5 7.5 0 1 1 16 5.7M16.5 1.5V6.3H11.7",
  mirror: "M12 3V21M9 7L3 18H9ZM15 7L21 18H15Z",
  copy: "M9 9H20V20H9ZM15 9V4H4V15H9",
  paste: "M8 5H5V21H19V5H16M8 3H16V8H8ZM9 13H15M9 17H15",
  delete: "M4 7H20M9 7V4H15V7M6 7L7 21H17L18 7M10 11V17M14 11V17",
  fit: "M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15M9 9H15V15H9Z",
  larger: "M12 5V19M5 12H19",
  smaller: "M5 12H19",
  currents: "M3 12H21M7 9.6A2.4 2.4 0 1 0 7 14.4A2.4 2.4 0 1 0 7 9.6M15 9.6A2.4 2.4 0 1 0 15 14.4A2.4 2.4 0 1 0 15 9.6M16 5L20 5M18 3L20 5L18 7",
  play: "M7 4.5L19 12L7 19.5Z",
  pause: "M8 5V19M16 5V19",
  repeat: "M5 11V9A3 3 0 0 1 8 6H19M16 3L19 6L16 9M19 13V15A3 3 0 0 1 16 18H5M8 15L5 18L8 21",
  help: "M8.5 9A3.5 3.5 0 1 1 13.5 12.1C12.4 12.7 12 13.4 12 14.8M12 18.2V18.6",
} as const;

export type IconName = keyof typeof ICONS;

export const icon = (name: IconName): SVGSVGElement =>
  svg(
    "svg",
    { viewBox: "0 0 24 24", class: "sch-icon", "aria-hidden": "true" },
    svg("path", { d: ICONS[name] }),
  );
