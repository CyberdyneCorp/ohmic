/** As the simulator reads names: only A to Z lose their case, so that `Я` and `я` are two nodes. */
export const lowerName = (name: string): string =>
  name.replace(/[A-Z]+/g, (letters) => letters.toLowerCase());
