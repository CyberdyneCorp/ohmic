/** The netlist and its files, one of which is on the screen. */

import { type Diagnostic as Mark, setDiagnostics } from "@codemirror/lint";
import { openSearchPanel } from "@codemirror/search";
import { type ChangeSet, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { Diagnostic, NetlistDocument, Place } from "../contracts";
import { type Range, visibleRange } from "./diagnostics";
import { setup } from "./setup";

/** A file by its path, or `null` for the netlist itself. */
export type FileName = string | null;

export interface WorkspaceOptions {
  /** Somebody typed in the file on the screen. */
  onEdit(file: FileName, changes: ChangeSet): void;
  /** The cursor or the text changed. */
  onUpdate(): void;
  onRun(): void;
}

export class Workspace {
  readonly #options: WorkspaceOptions;
  readonly #view: EditorView;
  /** The netlist first. The state of the active file is the one of the view. */
  readonly #states = new Map<FileName, EditorState>();
  #active: FileName = null;
  #document: NetlistDocument | null = null;
  #signals: string[] = [];
  #diagnostics: Diagnostic[] = [];

  /** Starts empty: `replace` brings the first document. */
  constructor(parent: HTMLElement, options: WorkspaceOptions) {
    this.#options = options;
    const state = this.#newState(null, "");
    this.#states.set(null, state);
    this.#view = new EditorView({ parent, state });
  }

  get active(): FileName {
    return this.#active;
  }

  get files(): string[] {
    return [...this.#states.keys()].filter((name) => name !== null);
  }

  get document(): NetlistDocument {
    if (this.#document) return this.#document;
    this.#states.set(this.#active, this.#view.state);
    const files = this.files.map((name) => [name, this.#state(name).doc.toString()]);
    const text = this.#state(null).doc.toString();
    this.#document = { text, files: Object.fromEntries(files) };
    return this.#document;
  }

  get cursor(): number {
    return this.#view.state.selection.main.head;
  }

  /** Shows another document. Files with the same text keep their history. */
  replace({ text, files }: NetlistDocument): void {
    const now = this.document;
    const next = new Map<FileName, string>([[null, text], ...Object.entries(files)]);
    const old = new Map(this.#states);
    this.#states.clear();
    for (const [name, content] of next) {
      const known = old.get(name);
      const present = name === null ? now.text : now.files[name];
      this.#states.set(name, known && present === content ? known : this.#newState(name, content));
    }
    this.#document = null;
    this.#diagnostics = [];
    this.#show(next.has(this.#active) ? this.#active : null);
  }

  select(file: FileName): void {
    if (file === this.#active || !this.#states.has(file)) return;
    this.#states.set(this.#active, this.#view.state);
    this.#show(file);
  }

  add(name: string, text: string): void {
    this.#states.set(name, this.#newState(name, text));
    this.#document = null;
    this.select(name);
  }

  rename(from: string, to: string): void {
    const { text, files } = this.document;
    const entries = Object.entries(files);
    if (this.#active === from) this.#active = to;
    this.#states.set(to, this.#newState(to, files[from] ?? ""));
    const renamed = entries.map(([name, content]) => [name === from ? to : name, content]);
    this.replace({ text, files: Object.fromEntries(renamed) });
  }

  remove(name: string): void {
    const { text, files } = this.document;
    this.replace({
      text,
      files: Object.fromEntries(Object.entries(files).filter(([other]) => other !== name)),
    });
  }

  setSignals(signals: string[]): void {
    this.#signals = signals;
  }

  setDiagnostics(diagnostics: Diagnostic[]): void {
    this.#diagnostics = diagnostics;
    this.#mark();
  }

  /** Selects a place, and shows its file first. */
  reveal(place: Place): void {
    this.select(place.file);
    if (this.#active !== place.file) return;
    const { from, to } = visibleRange(this.#view.state.doc, place);
    this.#view.focus();
    this.#view.dispatch({
      selection: { anchor: from, head: to },
      effects: EditorView.scrollIntoView(from, { y: "center" }),
    });
  }

  find(): void {
    openSearchPanel(this.#view);
  }

  focus(): void {
    this.#view.focus();
  }

  destroy(): void {
    this.#view.destroy();
  }

  #state(file: FileName): EditorState {
    const state = this.#states.get(file);
    if (!state) throw new Error(`there is no file ${file}`);
    return state;
  }

  #show(file: FileName): void {
    this.#active = file;
    this.#view.setState(this.#state(file));
    this.#mark();
    this.#options.onUpdate();
  }

  #newState(file: FileName, text: string): EditorState {
    return EditorState.create({
      doc: text,
      extensions: [
        setup({
          file,
          document: () => this.document,
          signals: () => this.#signals,
          run: () => this.#options.onRun(),
        }),
        EditorView.updateListener.of(({ docChanged, selectionSet, changes }) => {
          if (docChanged) {
            this.#document = null;
            this.#options.onEdit(file, changes);
          }
          if (docChanged || selectionSet) this.#options.onUpdate();
        }),
      ],
    });
  }

  #mark(): void {
    const { state } = this.#view;
    const marks = this.#diagnostics.flatMap((diagnostic): Mark[] => {
      const { place, severity, message, hint } = diagnostic;
      if (!place || place.file !== this.#active) return [];
      const range: Range = visibleRange(state.doc, place);
      return [{ ...range, severity, message: hint ? `${message}\n${hint}` : message }];
    });
    this.#view.dispatch(setDiagnostics(state, marks));
  }
}
