/** Splits the text of a statement as far as a drawing has to understand it. */

const CLOSING: Record<string, string> = { "(": ")", "{": "}", "[": "]" };

/** Words between spaces and commas. Brackets and quotes keep what they enclose together. */
export function wordsOf(text: string): string[] {
  const words: string[] = [];
  let word = "";
  const open: string[] = [];
  for (const letter of text) {
    const inner = open.at(-1);
    if (inner === letter) open.pop();
    else if (letter === "'" || letter === '"') open.push(letter);
    else if (inner !== "'" && inner !== '"' && CLOSING[letter]) open.push(CLOSING[letter]);
    if (open.length === 0 && /[\s,]/.test(letter)) {
      if (word !== "") words.push(word);
      word = "";
    } else {
      word += letter;
    }
  }
  return word === "" ? words : [...words, word];
}

/** The first word and everything after it. */
export function firstWord(text: string): [word: string, rest: string] {
  const [word = ""] = wordsOf(text);
  const start = text.indexOf(word);
  return [word, text.slice(start + word.length).replace(/^[\s,]+/, "").trimEnd()];
}

/** Whether what follows a word makes it the left side of `key=value`. */
export const isKey = (word: string, rest: string): boolean =>
  word.includes("=") || rest.startsWith("=");
