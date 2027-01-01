/** Builds the program before the first test, as a build can take longer than a test may. */

import { execFileSync } from "node:child_process";
import { root } from "./load";

export function setup(): void {
  execFileSync("cargo", ["build", "--locked", "--release", "-p", "ohmic"], { cwd: root, stdio: "inherit" });
}
