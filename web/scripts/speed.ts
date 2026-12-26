/** The table of speeds, from the numbers in docs/performance.md. */

export interface Speed {
  circuit: string;
  analysis: string;
  /** CPU time in milliseconds. */
  ohmic: number;
  /** The better of the two solvers. */
  ngspice: number;
}

export function readSpeeds(markdown: string): Speed[] {
  const start = markdown.indexOf("| Circuit | Analysis | Ohmic | ngspice | ngspice, KLU |");
  if (start < 0) throw new Error("docs/performance.md has no table of CPU times");
  const [, , ...rows] = (markdown.slice(start).split("\n\n")[0] ?? "").split("\n");
  return rows.map((row) => {
    const [circuit = "", analysis = "", ...times] = row.split("|").slice(1, -1).map((cell) => cell.trim());
    const [ohmic = NaN, ...ngspice] = times.slice(0, 3).map((cell) => Number(cell.replaceAll("*", "")));
    // One cell refers to the text: that solver took 26 seconds.
    return { circuit, analysis, ohmic, ngspice: Math.min(...ngspice.filter(Number.isFinite)) };
  });
}

/** The scale of the bars reaches from a sixth of the time to six times as much. */
const REACH = Math.log(6);

export function speedRows(markdown: string): string {
  const cell = (time: number, best: boolean) => `<td>${best ? `<b>${time}</b>` : time} ms</td>`;
  return readSpeeds(markdown)
    .sort((a, b) => a.ohmic / a.ngspice - b.ohmic / b.ngspice)
    .map(({ circuit, analysis, ohmic, ngspice }) => {
      const length = Math.log(ohmic / ngspice) / REACH;
      const side = length < 0 ? "faster" : "slower";
      const bar = `<span class="speed-bar" data-side="${side}" style="--length: ${Math.abs(length).toFixed(3)}"></span>`;
      return (
        `<tr><th scope="row">${circuit}</th><td>${analysis}</td>` +
        `${cell(ohmic, ohmic < ngspice)}${cell(ngspice, ngspice < ohmic)}` +
        `<td class="speed-scale" aria-hidden="true">${bar}</td></tr>`
      );
    })
    .join("\n");
}
