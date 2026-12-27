/** The tables and remarks below a Smith chart. */

import { chosenQuantities, holesOf, optimumOf, referenceOf, summary, withoutContours } from "../model/pull";
import { nameOf, type Scene } from "../model/scene";
import type { SmithPlot } from "../views/plot";
import { impedanceText, isPull, isReflection, markerOf, readChart, reflectionText, valueText } from "../views/smith";
import { dataTable } from "./tables";

export function addChart(scene: Scene, plot: SmithPlot, tables: HTMLElement[], remarks: string[]): void {
  if (isPull(scene)) addPull(scene, tables, remarks);
  else addReflections(scene, remarks);
  const marker = markerOf(scene);
  if (!marker) return;
  const { place, values } = readChart(scene, plot, marker);
  const rows = plot.legend.map(({ name }, index) => [name, values[index] ?? "–"]);
  tables.push(
    dataTable({
      title: "Marker",
      head: [{ text: "" }, { text: "Value" }],
      rows: [["Reflection coefficient", place[0]], ["Impedance", place[1]], ...rows],
    }),
  );
  if (values.includes("–")) remarks.push("At the marker, a value is missing: the points around it do not tell it.");
}

function addPull(scene: Scene, tables: HTMLElement[], remarks: string[]): void {
  const { curves, curve } = scene;
  const quantities = chosenQuantities(scene);
  const found = quantities.flatMap((quantity) =>
    curves.map((curve) => ({ quantity, curve, best: optimumOf(curve, quantity) })),
  );
  if (found.length > 0) {
    tables.push(
      dataTable({
        title: "Best places",
        head: ["", "Best", "Reflection", "Impedance"].map((text) => ({ text })),
        rows: found.map(({ quantity, curve, best }) => [
          [quantity.title, curve.label].filter(Boolean).join(", "),
          best ? valueText(best.value, quantity.unit) : "–",
          best ? reflectionText(best.place) : "–",
          best ? impedanceText(best.place, referenceOf(curve)) : "–",
        ]),
      }),
    );
  }
  const reason = withoutContours(curve);
  if (scene.table.curves.length > 1) {
    remarks.push(`${reason ? "Points" : "The contours"} are those of the step ${curve.label}. Small symbols are the best places of the others.`);
  }
  // More points may still come.
  if (reason && quantities.length > 0 && !scene.running) {
    remarks.push(
      `There are no contours: ${reason}. Three values in each direction of a rectangle are enough, ` +
        "or five angles with two magnitudes, one of which can be 0.",
    );
  }
  const failed = summary(curve, "failed");
  if (failed) {
    const crossed = holesOf(curve).length;
    const some = crossed > 0 ? `Crosses mark ${crossed} of them. ` : "";
    const crosses = crossed === failed ? "A cross marks each one. " : some;
    remarks.push(
      `${failed} of ${summary(curve, "points")} points did not converge. ${crosses}` +
        (reason ? "" : "The contours leave out the cells around them."),
    );
  }
  const atEdge = found.filter(({ best, curve: own }) => own === curve && best?.isAtEdge);
  for (const { quantity } of atEdge) {
    remarks.push(`${quantity.title} is best at the end of the grid. A larger grid may have a better place.`);
  }
}

function addReflections(scene: Scene, remarks: string[]): void {
  const others = scene.shown.filter(({ source }) => !isReflection(source));
  if (others.length > 0) {
    const names = others.map((channel) => nameOf(scene, channel)).join(", ");
    remarks.push(`The chart shows reflections such as s_1_1, and not ${names}.`);
  }
  remarks.push("Impedances are multiples of the z0 of the port.");
}
