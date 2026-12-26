/** Finds words in the documentation. */

export interface IndexedPage {
  /** Such as `guide/netlist`, and empty for the first page. */
  path: string;
  title: string;
  sections: { heading: string; anchor: string; text: string }[];
}

export interface Hit {
  title: string;
  heading: string;
  path: string;
  anchor: string;
  /** A piece of the text around the first word found, in parts of which every second one was looked for. */
  excerpt: string[];
}

const MOST_HITS = 30;
/** Letters of the text before and after what was found. */
const [BEFORE, AFTER] = [50, 130];

/** `.tran` and `v(out)` count without their marks, unless nothing else is left. */
function wanted(query: string): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return words.map((word) => word.replace(/^[.(]+|[),.;:]+$/g, "") || word);
}

const START = /[\p{L}\p{N}]/u;

/** How well a text has a word: as a whole, at the start of one, inside one, or not at all. */
function fit(text: string, word: string): number {
  let best = 0;
  for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + 1)) {
    const starts = at === 0 || !START.test(text.charAt(at - 1));
    const ends = !START.test(text.charAt(at + word.length));
    best = Math.max(best, starts && ends ? 3 : starts ? 2 : 1);
    if (best === 3) break;
  }
  return best;
}

/** Zero unless every word is there. Headings count more than titles, and titles more than text. */
function score(words: string[], title: string, heading: string, text: string): number {
  let sum = 0;
  let isOwn = false;
  for (const word of words) {
    const [inTitle, inHeading, inText] = [fit(title, word), fit(heading, word), fit(text, word)];
    const best = Math.max(inTitle * 4, inHeading * 8, inText);
    if (best === 0) return 0;
    isOwn ||= inHeading > 0 || inText > 0 || heading === "";
    sum += best;
  }
  // The title alone would bring every section of its page.
  return isOwn ? sum : 0;
}

export function search(index: readonly IndexedPage[], query: string): Hit[] {
  const words = wanted(query);
  if (words.length === 0) return [];
  const found = index.flatMap(({ path, title, sections }) =>
    sections.map(({ heading, anchor, text }) => ({
      points: score(words, title.toLowerCase(), heading.toLowerCase(), text.toLowerCase()),
      hit: { title, heading, path, anchor, text },
    })),
  );
  return found
    .filter(({ points }) => points > 0)
    .sort((a, b) => b.points - a.points)
    .slice(0, MOST_HITS)
    .map(({ hit: { text, ...hit } }) => ({ ...hit, excerpt: excerpt(text, words) }));
}

function excerpt(text: string, words: string[]): string[] {
  const pattern = new RegExp(`(${words.map((word) => word.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&")).join("|")})`, "gi");
  const first = Math.max(text.search(pattern), 0);
  const from = first <= BEFORE ? 0 : text.indexOf(" ", first - BEFORE) + 1;
  const to = first + AFTER >= text.length ? text.length : text.lastIndexOf(" ", first + AFTER);
  const piece = text.slice(from, Math.max(to, from));
  return `${from > 0 ? "… " : ""}${piece}${to < text.length ? " …" : ""}`.split(pattern);
}
