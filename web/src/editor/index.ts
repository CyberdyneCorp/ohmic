/**
 * The netlist editor: CodeMirror 6 with the language of Ohmic, a tab for every
 * file, the messages of the simulator, and the examples of the repository.
 */

import type { ChangeSet } from "@codemirror/state";
import type {
  CheckReport,
  Diagnostic,
  EditorEvents,
  EditorHandle,
  EditorOptions,
  Mount,
  NetlistDocument,
  Place,
} from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import { Edits, mergeDiagnostics } from "./diagnostics";
import "./editor.css";
import { ExampleDialog } from "./examples/dialog";
import { type Draft, Drafts } from "./files/drafts";
import { NameForm } from "./files/name-form";
import { fileNameFromTitle, placeFiles } from "./files/names";
import { FileTabs } from "./files/tabs";
import { normalized, readFile, saveFile } from "./files/transfer";
import { explainLine } from "./hover";
import { Menu, type MenuItem } from "./menu";
import { Problems } from "./problems";
import { type FileName, Workspace } from "./workspace";

/** Milliseconds without typing after which the netlist is stored. */
const SAVE_DELAY = 600;

export const mountEditor: Mount<EditorOptions, EditorHandle> = (element, options) =>
  new NetlistEditor(element, options);

class NetlistEditor implements EditorHandle {
  readonly #events = new Emitter<EditorEvents>();
  readonly #root: HTMLElement;
  readonly #workspace: Workspace;
  readonly #tabs: FileTabs;
  readonly #nameForm = new NameForm();
  readonly #notice = h("div", { class: "editor-notice", role: "status" });
  readonly #guide = h("div", { class: "editor-guide" });
  readonly #saved = h("span", { class: "editor-saved", role: "status" });
  readonly #problems = new Problems((diagnostic) => this.#showProblem(diagnostic));
  readonly #examples: ExampleDialog;
  readonly #picker = h("input", { type: "file", multiple: true, hidden: true, "aria-label": "Files" });
  readonly #run = h("button", { class: "button button-run", type: "button" }, "Run");
  readonly #stop = h("button", { class: "button button-stop", type: "button" }, "Stop");

  readonly #drafts = new Drafts();
  /** Edits of one document replace each other in the drafts. */
  #draft = crypto.randomUUID() as string;
  #saveTimer: ReturnType<typeof setTimeout> | null = null;

  /** From the last check and the last simulation. */
  #checked: Diagnostic[] = [];
  #simulated: Diagnostic[] = [];
  readonly #sinceRun = new Edits();
  readonly #sinceShown = new Edits();
  #isEditedSinceRun = false;

  constructor(element: HTMLElement, options: EditorOptions) {
    const paper = h("div", { class: "editor-paper paper", role: "tabpanel" });
    this.#workspace = new Workspace(paper, {
      onEdit: (file, changes) => this.#edited(file, changes),
      onUpdate: () => this.#showCursor(),
      onRun: () => this.#events.emit("run", undefined),
    });
    this.#tabs = new FileTabs({
      panel: paper,
      onSelect: (file) => this.#select(file),
      onAdd: () => this.#addFile(),
    });
    this.#examples = new ExampleDialog(({ text }) => {
      this.#open({ text, files: {} });
      this.#events.emit("run", undefined);
    });
    this.#root = h(
      "div",
      { class: "editor" },
      this.#toolbar(),
      this.#notice,
      h("div", { class: "editor-sheet" }, this.#tabs.element, this.#nameForm.element, paper),
      h("div", { class: "editor-foot" }, this.#guide, this.#saved),
      this.#problems.element,
      this.#examples.element,
      this.#picker,
    );
    this.#connect();
    element.replaceChildren(this.#root);
    this.setDocument(options.document);
    this.#offerDraft();
  }

  on<Name extends keyof EditorEvents>(
    name: Name,
    listener: (event: EditorEvents[Name]) => void,
  ): () => void {
    return this.#events.on(name, listener);
  }

  getDocument(): NetlistDocument {
    return this.#workspace.document;
  }

  setDocument({ text, files }: NetlistDocument): void {
    this.#saveNow();
    this.#draft = crypto.randomUUID();
    const entries = Object.entries(files).map(([name, content]) => [name, normalized(content)]);
    this.#workspace.replace({ text: normalized(text), files: Object.fromEntries(entries) });
    this.#checked = [];
    this.#simulated = [];
    this.#nameForm.close();
    this.#saved.textContent = "";
    this.#showDiagnostics();
  }

  setReport(report: CheckReport): void {
    this.#checked = report.diagnostics;
    // What the simulation said is about an older text.
    if (this.#isEditedSinceRun) this.#simulated = [];
    if (report.signals.length > 0) this.#workspace.setSignals(report.signals);
    this.#showDiagnostics();
  }

  setDiagnostics(diagnostics: Diagnostic[]): void {
    this.#simulated = diagnostics.flatMap((diagnostic) => this.#sinceRun.move(diagnostic) ?? []);
    this.#showDiagnostics();
  }

  setRunning(running: boolean): void {
    this.#stop.disabled = !running;
    if (!running) return;
    this.#sinceRun.clear();
    this.#isEditedSinceRun = false;
  }

  reveal(place: Place): void {
    const known = { severity: "error", code: "", message: "", hint: null, place } as const;
    this.#showPlace(this.#sinceRun.move(known)?.place ?? place);
  }

  focus(): void {
    this.#workspace.focus();
  }

  destroy(): void {
    this.#saveNow();
    removeEventListener("pagehide", this.#saveNow);
    this.#events.clear();
    this.#workspace.destroy();
    this.#root.remove();
  }

  #toolbar(): HTMLElement {
    const examples = h("button", { class: "button", type: "button" }, "Examples");
    examples.addEventListener("click", () => void this.#examples.show());
    const file = new Menu("File", () => this.#fileCommands());
    this.#run.title = "Ctrl+Enter";
    this.#run.setAttribute("aria-keyshortcuts", "Control+Enter");
    this.#stop.disabled = true;
    return h("div", { class: "editor-bar" }, this.#run, this.#stop, examples, file.element);
  }

  #connect(): void {
    this.#run.addEventListener("click", () => this.#events.emit("run", undefined));
    this.#stop.addEventListener("click", () => this.#events.emit("stop", undefined));
    this.#picker.addEventListener("change", () => {
      void this.#read([...(this.#picker.files ?? [])]);
      this.#picker.value = "";
    });
    const hasFiles = (event: DragEvent) => event.dataTransfer?.types.includes("Files") ?? false;
    this.#root.addEventListener("dragover", (event) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      this.#root.dataset["drop"] = "true";
    });
    this.#root.addEventListener("dragleave", ({ relatedTarget }) => {
      if (!this.#root.contains(relatedTarget as Node | null)) delete this.#root.dataset["drop"];
    });
    // Before CodeMirror, which would insert the text of the file.
    this.#root.addEventListener(
      "drop",
      (event) => {
        delete this.#root.dataset["drop"];
        if (!hasFiles(event)) return;
        event.preventDefault();
        event.stopPropagation();
        void this.#read([...(event.dataTransfer?.files ?? [])]);
      },
      { capture: true },
    );
    addEventListener("pagehide", this.#saveNow);
  }

  #fileCommands(): MenuItem[] {
    const { active, document } = this.#workspace;
    const name = active ?? fileNameFromTitle(document.text);
    const items: MenuItem[] = [
      { label: "New netlist", action: () => this.#open({ text: "Untitled\n\n.end\n", files: {} }) },
      { label: "Open files…", action: () => this.#picker.click() },
      { label: `Save ${name}`, action: () => this.#save(name) },
      { label: "Find and replace", key: "Ctrl+F", action: () => this.#workspace.find() },
    ];
    if (active !== null) {
      items.push(
        { label: `Rename ${active}…`, action: () => this.#renameFile(active) },
        { label: `Remove ${active}`, action: () => this.#removeFile(active) },
      );
    }
    const drafts = this.#drafts.list().filter(({ id }) => id !== this.#draft);
    for (const draft of drafts.slice(0, 5)) {
      const label = `Restore ${draftTitle(draft)}`;
      items.push({ label, key: draftTime(draft), action: () => this.#open(draft.document) });
    }
    return items;
  }

  /** Shows a document that the user chose. The one before stays in the drafts. */
  #open(document: NetlistDocument): void {
    this.setDocument(document);
    this.#notice.replaceChildren();
    this.#events.emit("change", this.getDocument());
  }

  async #read(files: File[]): Promise<void> {
    try {
      const opened = await Promise.all(files.map(readFile));
      const before = this.getDocument();
      const next = placeFiles(opened, before);
      if (next.text !== before.text) return this.#open(next);
      for (const name of Object.keys(next.files)) {
        if (next.files[name] !== before.files[name]) this.#workspace.add(name, next.files[name] ?? "");
      }
      this.#filesChanged();
    } catch (error) {
      const text = error instanceof Error ? error.message : String(error);
      this.#notice.replaceChildren(h("p", { class: "error" }, text));
    }
  }

  #save(name: string): void {
    const { text, files } = this.getDocument();
    const { active } = this.#workspace;
    saveFile(name, [active === null ? text : (files[active] ?? "")]);
  }

  #select(file: FileName): void {
    this.#workspace.select(file);
    this.#showTabs();
  }

  #addFile(): void {
    this.#nameForm.ask("Path for .include", "models.lib", this.#workspace.files, (name) => {
      this.#workspace.add(name, "");
      this.#filesChanged();
      this.#workspace.focus();
    });
  }

  #renameFile(file: string): void {
    const others = this.#workspace.files.filter((name) => name !== file);
    this.#nameForm.ask("Path for .include", file, others, (name) => {
      if (name !== file) this.#workspace.rename(file, name);
      this.#filesChanged();
    });
  }

  #removeFile(file: string): void {
    // A draft of its own, so that the file can come back.
    this.#keep();
    this.#draft = crypto.randomUUID();
    this.#workspace.remove(file);
    this.#filesChanged();
  }

  #filesChanged(): void {
    this.#checked = [];
    this.#simulated = [];
    this.#showDiagnostics();
    this.#changed();
  }

  #edited(file: FileName, changes: ChangeSet): void {
    this.#sinceRun.add(file, changes);
    this.#sinceShown.add(file, changes);
    this.#isEditedSinceRun = true;
    this.#changed();
  }

  #changed(): void {
    if (this.#saveTimer) clearTimeout(this.#saveTimer);
    this.#saveTimer = setTimeout(this.#saveNow, SAVE_DELAY);
    this.#events.emit("change", this.getDocument());
  }

  /** Stores what was typed and is not stored yet. */
  #saveNow = (): void => {
    if (this.#saveTimer) this.#keep();
  };

  #keep(): void {
    if (this.#saveTimer) clearTimeout(this.#saveTimer);
    this.#saveTimer = null;
    const document = this.getDocument();
    const isSaved = this.#drafts.save({ id: this.#draft, time: Date.now(), document });
    this.#saved.textContent = isSaved ? "Kept in this browser" : "This browser keeps nothing";
  }

  /** After a visit that ended with a netlist typed by hand. */
  #offerDraft(): void {
    const [draft] = this.#drafts.list();
    if (!draft) return;
    const restore = h("button", { class: "button", type: "button" }, "Restore");
    const dismiss = h("button", { class: "button", type: "button" }, "Not now");
    restore.addEventListener("click", () => this.#open(draft.document));
    dismiss.addEventListener("click", () => this.#notice.replaceChildren());
    const text = `Your last netlist is still here: ${draftTitle(draft)}, ${draftTime(draft)}.`;
    this.#notice.replaceChildren(h("p", {}, text), restore, dismiss);
  }

  #showDiagnostics(): void {
    const all = mergeDiagnostics(this.#checked, this.#simulated);
    this.#sinceShown.clear();
    this.#workspace.setDiagnostics(all);
    this.#problems.show(all);
    this.#showTabs(all);
  }

  #showTabs(diagnostics = mergeDiagnostics(this.#checked, this.#simulated)): void {
    const marked = diagnostics.flatMap(({ severity, place }) =>
      severity === "error" && place ? [place.file] : [],
    );
    this.#tabs.show(this.#workspace.files, this.#workspace.active, new Set(marked));
  }

  #showProblem(diagnostic: Diagnostic): void {
    const { place } = this.#sinceShown.move(diagnostic) ?? diagnostic;
    if (place) this.#showPlace(place);
  }

  #showPlace(place: Place): void {
    this.#workspace.reveal(place);
    this.#showTabs();
  }

  /** What the statement at the cursor is, for those who have no pointer to hover. */
  #showCursor(): void {
    const { active, cursor, document } = this.#workspace;
    const text = active === null ? document.text : (document.files[active] ?? "");
    const found = explainLine(text, cursor, active === null);
    const parts = found ? [h("strong", {}, found.title), " ", h("code", {}, found.syntax)] : [];
    this.#guide.replaceChildren(...parts);
  }
}

function draftTitle({ document }: Draft): string {
  const title = document.text.split("\n", 1)[0]?.trim() || "Untitled";
  return title.length > 32 ? `${title.slice(0, 31)}…` : title;
}

function draftTime({ time }: Draft): string {
  return new Date(time).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}
