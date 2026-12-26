/** How the panes of the simulator share the window. Two columns of two panes each. */

export const PANES = ["schematic", "netlist", "scope", "readings"] as const;
export type PaneName = (typeof PANES)[number];

export const COLUMNS: [upper: PaneName, lower: PaneName][] = [
  ["schematic", "netlist"],
  ["scope", "readings"],
];

export interface Layout {
  /** The share of the left column, and in each column that of the upper pane. */
  columns: number;
  rows: [left: number, right: number];
  collapsed: PaneName[];
}

export const INITIAL_LAYOUT: Layout = { columns: 0.45, rows: [0.55, 0.72], collapsed: [] };

/** Pixels of the window below which the controls of the oscilloscope need the room of the results. */
const LOW = 800;

/** Where nobody arranged the panes: only one form of the circuit is open, the one that it has. */
export function layoutFor(kind: "schematic" | "netlist", height: number): Layout {
  const other = kind === "schematic" ? "netlist" : "schematic";
  return { ...INITIAL_LAYOUT, collapsed: height < LOW ? [other, "readings"] : [other] };
}

const LEAST = 0.15;

export const clampShare = (share: number): number => Math.min(Math.max(share, LEAST), 1 - LEAST);

export function toggle(layout: Layout, pane: PaneName): Layout {
  const { collapsed } = layout;
  const others = collapsed.filter((name) => name !== pane);
  return { ...layout, collapsed: others.length < collapsed.length ? others : [...collapsed, pane] };
}

export interface Tracks {
  columns: string;
  rows: [left: string, right: string];
  /** Columns of which both panes are collapsed become a narrow strip. */
  strips: [left: boolean, right: boolean];
}

/** The tracks of the grids, with a splitter of its own width between two tracks. */
export function tracks({ columns, rows, collapsed }: Layout): Tracks {
  const closed = COLUMNS.map((panes) => panes.map((pane) => collapsed.includes(pane)));
  const strips = closed.map((panes) => panes.every(Boolean)) as [boolean, boolean];
  return {
    columns: split(columns, strips),
    rows: rows.map((share, column) =>
      strips[column] ? "auto auto auto" : split(share, closed[column] as [boolean, boolean]),
    ) as [string, string],
    strips,
  };
}

function split(share: number, [first, second]: [boolean, boolean]): string {
  // Shares below 1fr would leave room empty when the other track is closed.
  const track = (closed: boolean, size: number) => (closed ? "auto" : `minmax(0, ${(size * 100).toFixed(2)}fr)`);
  return `${track(first, share)} auto ${track(second, 1 - share)}`;
}

/** Reads what was saved, or gives `null` if it is something else. */
export function parseLayout(value: unknown): Layout | null {
  if (typeof value !== "object" || value === null) return null;
  const { columns, rows, collapsed } = value as Record<string, unknown>;
  const [left, right] = Array.isArray(rows) ? (rows as unknown[]) : [];
  const isShare = (share: unknown): share is number => typeof share === "number" && share > 0 && share < 1;
  if (!isShare(columns) || !isShare(left) || !isShare(right)) return null;
  if (!Array.isArray(collapsed)) return null;
  const known = PANES.filter((pane) => collapsed.includes(pane));
  return { columns: clampShare(columns), rows: [clampShare(left), clampShare(right)], collapsed: known };
}
