// Turns what a program wrote to a terminal into a drawing of its last screen.

const CELL = { width: 8.4, height: 17, baseline: 12.6 };

/** Follows the escape sequences that the terminal interface of Ohmic uses. */
export function screen(output, columns, rows, defaults) {
  const blank = () => ({ text: " ", ...defaults });
  let cells = Array.from({ length: rows }, () => Array.from({ length: columns }, blank));
  let [row, column] = [0, 0];
  let style = { ...defaults };
  const sequence = /\x1b\[([?>=]?)([\d;:]*)[ !]?([a-zA-Z@`~])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1bP[^\x1b]*\x1b\\|\x1b[()][A-Z0-9]|\x1b[=>78cDEHM]|\r|\n|\x08|[^\x1b\r\n\x08]/gu;
  for (const [all, mark, numbers, command] of output.matchAll(sequence)) {
    const values = (numbers ?? "").split(/[;:]/).map(Number);
    if (command === undefined) {
      if (all === "\r") column = 0;
      else if (all === "\n") row += 1;
      else if (all === "\x08") column -= 1;
      else if (!all.startsWith("\x1b")) {
        if (cells[row]?.[column]) cells[row][column] = { text: all, ...style };
        column += 1;
      }
    } else if (mark) continue;
    else if (command === "H" || command === "f") [row, column] = [(values[0] || 1) - 1, (values[1] || 1) - 1];
    else if (command === "A") row -= values[0] || 1;
    else if (command === "B") row += values[0] || 1;
    else if (command === "C") column += values[0] || 1;
    else if (command === "D") column -= values[0] || 1;
    else if (command === "G") column = (values[0] || 1) - 1;
    else if (command === "d") row = (values[0] || 1) - 1;
    else if (command === "J") cells = cells.map((line) => line.map(() => ({ ...blank(), ground: style.ground })));
    else if (command === "K") for (let at = column; at < columns; at += 1) cells[row][at] = { ...blank(), ground: style.ground };
    else if (command === "m") style = restyle(style, values, defaults);
    else throw new Error(`unknown terminal sequence ${JSON.stringify(all)}`);
  }
  return cells;
}

const hex = (parts) => `#${parts.map((part) => part.toString(16).padStart(2, "0")).join("")}`;

function restyle(before, values, defaults) {
  const style = { ...before };
  for (let at = 0; at < values.length; at += 1) {
    const value = values[at];
    if (value === 0) Object.assign(style, defaults, { bold: false, reverse: false });
    else if (value === 1) style.bold = true;
    else if (value === 22) style.bold = false;
    else if (value === 7) style.reverse = true;
    else if (value === 27) style.reverse = false;
    else if (value === 39) style.ink = defaults.ink;
    else if (value === 49) style.ground = defaults.ground;
    else if ((value === 38 || value === 48) && values[at + 1] === 2) {
      style[value === 38 ? "ink" : "ground"] = hex(values.slice(at + 2, at + 5));
      at += 4;
    } else if (![2, 3, 4, 23, 24].includes(value)) throw new Error(`unknown terminal style ${values}`);
  }
  return style;
}

const number = (value) => Number(value.toFixed(1));

/** Box drawing, as the sides that a line reaches from the middle: up, right, down, left. */
const LINES = {
  ...{ "─": "rl", "│": "ud", "┌": "rd", "┐": "ld", "└": "ur", "┘": "ul", "├": "urd", "┤": "uld" },
  ...{ "┬": "rld", "┴": "url", "┼": "urdl", "╭": "rd", "╮": "ld", "╰": "ur", "╯": "ul" },
  ...{ "━": "rl", "┃": "ud", "╴": "l", "╵": "u", "╶": "r", "╷": "d" },
};

function linePath(sides, x, y) {
  const [cx, cy] = [number(x + CELL.width / 2), number(y + CELL.height / 2)];
  const ends = { u: `V${number(y)}`, d: `V${number(y + CELL.height)}`, l: `H${number(x)}`, r: `H${number(x + CELL.width)}` };
  return [...sides].map((side) => `M${cx} ${cy}${ends[side]}`).join("");
}

/** The dots of a braille character, which plots are made of. */
function dots(character, x, y) {
  const bits = character.codePointAt(0) - 0x2800;
  const places = [[0, 0], [0, 1], [0, 2], [1, 0], [1, 1], [1, 2], [0, 3], [1, 3]];
  return places
    .filter((_, bit) => bits & (1 << bit))
    .map(([dx, dy]) => `M${number(x + 1.2 + dx * 4.2)} ${number(y + 1.2 + dy * 4.25)}h1.9v1.9h-1.9z`)
    .join("");
}

/** The part of a cell that a block character fills: left, top, width, height. */
function block(character) {
  const code = character.codePointAt(0);
  if (code === 0x2580) return [0, 0, 1, 0.5];
  if (code >= 0x2581 && code <= 0x2588) return [0, 1 - (code - 0x2580) / 8, 1, (code - 0x2580) / 8];
  if (code >= 0x2589 && code <= 0x258f) return [0, 0, (0x2590 - code) / 8, 1];
  if (code === 0x2590) return [0.5, 0, 0.5, 1];
  return null;
}

const escape = (text) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");

export function drawing(cells, label) {
  const [width, height] = [number((cells[0]?.length ?? 0) * CELL.width), cells.length * CELL.height];
  const grounds = [];
  const texts = [];
  /** Lines and dots by colour. */
  const strokes = new Map();
  const fills = new Map();
  const add = (map, colour, path) => map.set(colour, (map.get(colour) ?? "") + path);
  cells.forEach((line, row) => {
    const y = row * CELL.height;
    let run = null;
    let ground = null;
    line.forEach((cell, column) => {
      const x = column * CELL.width;
      const [ink, back] = cell.reverse ? [cell.ground, cell.ink] : [cell.ink, cell.ground];
      if (ground?.back === back) ground.width += CELL.width;
      else grounds.push((ground = { back, x, y, width: CELL.width }));
      const shape = block(cell.text);
      const isDrawn = LINES[cell.text] || shape || /[\u2800-\u28ff]/.test(cell.text);
      if (LINES[cell.text]) add(strokes, ink, linePath(LINES[cell.text], x, y));
      else if (shape) {
        const [left, top, wide, high] = shape;
        const from = `M${number(x + left * CELL.width)} ${number(y + top * CELL.height)}`;
        add(fills, ink, `${from}h${number(wide * CELL.width)}v${number(high * CELL.height)}h${number(-wide * CELL.width)}z`);
      } else if (isDrawn) add(fills, ink, dots(cell.text, x, y));
      if (isDrawn) run = null;
      else if (run && run.ink === ink && run.bold === cell.bold) run.text += cell.text;
      else texts.push((run = { ink, bold: cell.bold, x, y: y + CELL.baseline, text: cell.text }));
    });
  });
  const base = mostCommon(grounds);
  return [
    `<svg viewBox="0 0 ${width} ${height}" role="img" aria-label="${escape(label)}" font-family="Commit Mono, monospace" font-size="14">`,
    `<rect width="${width}" height="${height}" fill="${base}"/>`,
    ...grounds
      .filter(({ back }) => back !== base)
      .map(({ back, x, y, width }) => `<rect x="${number(x)}" y="${y}" width="${number(width + 0.3)}" height="${CELL.height + 0.3}" fill="${back}"/>`),
    ...[...strokes].map(([ink, path]) => `<path d="${path}" stroke="${ink}" fill="none"/>`),
    ...[...fills].map(([ink, path]) => `<path d="${path}" fill="${ink}"/>`),
    ...texts.flatMap(textElements),
    "</svg>",
    "",
  ].join("\n");
}

/** One element for each group of words, because a page draws several spaces as one. */
function textElements({ ink, bold, x, y, text }) {
  const weight = bold ? ' font-weight="700"' : "";
  return [...text.matchAll(/\S+(?: \S+)*/g)].map(({ 0: words, index }) => {
    // Keeps the letters in their cells, whatever font draws them.
    const length = words.length > 1 ? ` textLength="${number(words.length * CELL.width)}"` : "";
    const place = `x="${number(x + index * CELL.width)}" y="${number(y)}"${length}`;
    return `<text ${place} fill="${ink}"${weight}>${escape(words)}</text>`;
  });
}

function mostCommon(grounds) {
  const sizes = new Map();
  for (const { back, width } of grounds) sizes.set(back, (sizes.get(back) ?? 0) + width);
  return [...sizes].sort((a, b) => b[1] - a[1])[0][0];
}
