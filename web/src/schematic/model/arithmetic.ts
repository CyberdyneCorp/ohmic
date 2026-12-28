/** Whole numbers from the expressions that stand in the ranges of Verilog, such as `bits-1`. */

type Names = ReadonlyMap<string, number>;
type Operation = (a: number, b: number) => number;

const TOKEN = /\s*(\d*\s*'s?[bdho][\da-f_]+|\d[\d_]*|\$?[a-z_][\w$]*|\*\*|<<|>>|[-+*/%()])/iy;
const SIZED = /^\d*\s*'s?([bdho])([\da-f_]+)$/i;
const BASES: Record<string, number> = { b: 2, o: 8, d: 10, h: 16 };

/** Operators that bind more loosely come first. */
const LEVELS: Record<string, Operation>[] = [
  { "<<": (a, b) => a * 2 ** b, ">>": (a, b) => Math.floor(a / 2 ** b) },
  { "+": (a, b) => a + b, "-": (a, b) => a - b },
  { "*": (a, b) => a * b, "/": (a, b) => Math.trunc(a / b), "%": (a, b) => a % b },
];

function tokensOf(text: string): string[] | null {
  const tokens: string[] = [];
  TOKEN.lastIndex = 0;
  let end = 0;
  for (let found = TOKEN.exec(text); found; found = TOKEN.exec(text)) {
    tokens.push(found[1] ?? "");
    end = TOKEN.lastIndex;
  }
  return text.slice(end).trim() === "" ? tokens : null;
}

class Reader {
  #at = 0;
  readonly #tokens: string[];
  readonly #names: Names;

  constructor(tokens: string[], names: Names) {
    this.#tokens = tokens;
    this.#names = names;
  }

  get isDone(): boolean {
    return this.#at === this.#tokens.length;
  }

  level(index = 0): number {
    const operations = LEVELS[index];
    if (!operations) return this.#power();
    let value = this.level(index + 1);
    for (;;) {
      const operation = operations[this.#tokens[this.#at] ?? ""];
      if (!operation) return value;
      this.#at++;
      value = operation(value, this.level(index + 1));
    }
  }

  #power(): number {
    const base = this.#single();
    if (this.#tokens[this.#at] !== "**") return base;
    this.#at++;
    return base ** this.#power();
  }

  #single(): number {
    const token = this.#tokens[this.#at++] ?? "";
    if (token === "-") return -this.#single();
    if (token === "+") return this.#single();
    if (token === "(") return this.#inside();
    if (token === "$clog2") {
      this.#at++;
      return Math.ceil(Math.log2(Math.max(this.#inside(), 1)));
    }
    const [, base, digits = ""] = SIZED.exec(token) ?? [];
    if (base) return parseInt(digits.replaceAll("_", ""), BASES[base.toLowerCase()]);
    return /^\d/.test(token) ? Number(token.replaceAll("_", "")) : (this.#names.get(token) ?? NaN);
  }

  /** After an opening bracket. */
  #inside(): number {
    const value = this.level();
    return this.#tokens[this.#at++] === ")" ? value : NaN;
  }
}

/** The value, or `null` if it is not a whole number that can be told here. */
export function wholeNumber(text: string, names: Names): number | null {
  const tokens = tokensOf(text);
  if (!tokens || tokens.length === 0 || tokens.length > 200) return null;
  const reader = new Reader(tokens, names);
  const value = reader.level();
  return reader.isDone && Number.isSafeInteger(value) ? value : null;
}
