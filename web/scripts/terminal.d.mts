export interface Colours {
  ink: string;
  ground: string;
}

export interface Cell extends Colours {
  text: string;
  bold?: boolean;
  reverse?: boolean;
}

export function screen(output: string, columns: number, rows: number, defaults: Colours): Cell[][];
export function drawing(cells: Cell[][], label: string): string;
