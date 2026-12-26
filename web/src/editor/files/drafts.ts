/** Netlists that this browser keeps, so that closing the page loses nothing. */

import type { NetlistDocument } from "../../contracts";

export interface Draft {
  id: string;
  /** Milliseconds since 1970. */
  time: number;
  document: NetlistDocument;
}

const KEY = "ohmic.drafts";
const MOST = 12;

export class Drafts {
  readonly #storage: Storage | null;

  constructor(storage = browserStorage()) {
    this.#storage = storage;
  }

  /** The newest first. */
  list(): Draft[] {
    try {
      const stored: unknown = JSON.parse(this.#storage?.getItem(KEY) ?? "[]");
      return Array.isArray(stored) ? stored.filter(isDraft) : [];
    } catch {
      return [];
    }
  }

  /** Keeps a draft in place of its older version. Says whether that worked. */
  save(draft: Draft): boolean {
    const others = this.list().filter(({ id }) => id !== draft.id);
    let drafts = [draft, ...others].slice(0, MOST);
    // When the space is used up, older drafts make room.
    while (drafts.length > 0) {
      if (this.#write(drafts)) return true;
      drafts = drafts.slice(0, -1);
    }
    return false;
  }

  #write(drafts: Draft[]): boolean {
    try {
      this.#storage?.setItem(KEY, JSON.stringify(drafts));
      return this.#storage !== null;
    } catch {
      return false;
    }
  }
}

/** Some browsers forbid storage, and then even asking for it fails. */
function browserStorage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

function isDraft(value: unknown): value is Draft {
  const { id, time, document } = (value ?? {}) as Partial<Draft>;
  const files = document?.files;
  return (
    typeof id === "string" &&
    typeof time === "number" &&
    typeof document?.text === "string" &&
    typeof files === "object" &&
    files !== null &&
    Object.values(files).every((text) => typeof text === "string")
  );
}
