/** How much room words take, measured in the fonts of the drawing. */

/** Letters of about the same width in the regular font, and that width in grid steps. */
const WIDTHS: [letters: string, width: number][] = [
  ["'|!,.:I`ijl", 0.25],
  ['; "[]f', 0.33],
  ["()\\rt{}-/", 0.42],
  ["1*?J^sxyz", 0.51],
  ["7FLT_acekv", 0.56],
  ["04689ABCDGKRX~", 0.66],
  ["#&HNQUµ…", 0.71],
  ["Ow", 0.77],
  ["%ΩMWm", 0.92],
  ["@", 1.05],
];
const USUAL_WIDTH = 0.61;
/** Names have the bold font. */
const BOLD = 1.07;

const WIDTH_OF = new Map(
  WIDTHS.flatMap(([letters, width]) => [...letters].map((letter) => [letter, width] as const)),
);

/** The width of a line of words in grid steps. */
export function widthOfText(text: string, isBold: boolean): number {
  const width = [...text].reduce((sum, letter) => sum + (WIDTH_OF.get(letter) ?? USUAL_WIDTH), 0);
  return width * (isBold ? BOLD : 1);
}
