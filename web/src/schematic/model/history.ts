/** Undo and redo. Documents never change, so old ones are simply kept. */

const LIMIT = 200;

export class History<State> {
  #past: State[] = [];
  #future: State[] = [];
  #present: State;
  #topic: string | null = null;

  constructor(state: State) {
    this.#present = state;
  }

  get present(): State {
    return this.#present;
  }

  get canUndo(): boolean {
    return this.#past.length > 0;
  }

  get canRedo(): boolean {
    return this.#future.length > 0;
  }

  /** Steps in a row with the same topic, such as typing a value, are undone at once. */
  push(state: State, topic: string | null = null): void {
    if (topic === null || topic !== this.#topic) {
      this.#past = [...this.#past, this.#present].slice(-LIMIT);
    }
    this.#present = state;
    this.#future = [];
    this.#topic = topic;
  }

  undo(): void {
    this.#step(this.#past, this.#future);
  }

  redo(): void {
    this.#step(this.#future, this.#past);
  }

  #step(from: State[], to: State[]): void {
    const next = from.pop();
    if (next === undefined) return;
    to.push(this.#present);
    this.#present = next;
    this.#topic = null;
  }
}
