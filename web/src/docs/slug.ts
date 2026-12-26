/** The anchor that GitHub gives to a heading, so that links work there and here. */
export function slug(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, "")
    .replaceAll(" ", "-");
}

/** Gives every heading of a page its own anchor: the second `Limits` is `limits-1`. */
export function slugger(): (text: string) => string {
  const used = new Set<string>();
  return (text) => {
    const first = slug(text);
    let anchor = first;
    for (let count = 1; used.has(anchor); count += 1) anchor = `${first}-${count}`;
    used.add(anchor);
    return anchor;
  };
}
