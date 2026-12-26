/** Keeps drawings in the browser, so that closing the page loses nothing. */

import type { SchematicDocument } from "../contracts";
import { readSchematic } from "./model/read";

const KEY = "ohmic.drawings";
const LIMIT = 8;

export interface Draft {
  /** The same while one drawing is edited. */
  id: string;
  /** Milliseconds since 1970. */
  saved: number;
  document: SchematicDocument;
}

export const newDraftId = (): string =>
  `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;

/** The newest first. Damaged ones are left out. */
export function loadDrafts(): Draft[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(data) ? data.flatMap(readDraft) : [];
  } catch {
    return [];
  }
}

function readDraft(data: Partial<Draft> | null): Draft[] {
  try {
    const { id, saved, document } = data ?? {};
    if (typeof id !== "string" || typeof saved !== "number") return [];
    return [{ id, saved, document: readSchematic(document) }];
  } catch {
    return [];
  }
}

/** Whether it could be saved: browsers may forbid it or be full. */
export function saveDraft(id: string, document: SchematicDocument): boolean {
  const others = loadDrafts().filter((draft) => draft.id !== id);
  const drafts: Draft[] = [{ id, saved: Date.now(), document }, ...others];
  try {
    localStorage.setItem(KEY, JSON.stringify(drafts.slice(0, LIMIT)));
    return true;
  } catch {
    return false;
  }
}

/** What was drawn last, for a page that wants to go on with it. */
export const lastDrawing = (): SchematicDocument | null => loadDrafts()[0]?.document ?? null;
