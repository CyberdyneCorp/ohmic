/** Where the pages, the repository and their files are. */

import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

/** The folder `web`. */
export const web = dirname(dirname(dirname(fileURLToPath(import.meta.url))));
export const root = dirname(web);

/** GitHub Pages serves the site from a folder with the name of the repository. */
export const BASE = "/ohmic/";
/** Links in Markdown to pages without a Markdown file start with this, so that they work on GitHub too. */
export const SITE = `https://cyberdynecorp.github.io${BASE}`;
export const REPOSITORY = "https://github.com/CyberdyneCorp/ohmic";

/** The address of a page, by its path such as `guide/netlist`, which is empty for the first page. */
export const pageAddress = (path: string): string => `${BASE}docs/${path === "" ? "" : `${path}/`}`;
