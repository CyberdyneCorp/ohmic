/** The netlists of the folder `examples`, for the menu of the simulator. */

const FILES = import.meta.glob<string>("../../../../examples/**/*.cir", {
  query: "?raw",
  import: "default",
  eager: true,
});

export interface Example {
  /** The path below `examples` without its ending, such as `amplifiers/cascode`. */
  name: string;
  title: string;
  /** `Basics`, or the name of the folder. */
  group: string;
  text: string;
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export const EXAMPLES: Example[] = Object.entries(FILES)
  // Scripts only run on the command line.
  .filter(([, text]) => !/^\.control/m.test(text))
  .map(([path, text]) => {
    const name = path.replace(/^.*\/examples\//, "").replace(/\.cir$/, "");
    const [folder, file] = name.split("/");
    return { name, title: text.split("\n", 1)[0] ?? name, group: file ? capital(folder ?? "") : "Basics", text };
  });
