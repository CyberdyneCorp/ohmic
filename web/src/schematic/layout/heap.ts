/** Numbers by their keys, the least first. */
export class Heap {
  readonly #keys: number[] = [];
  readonly #values: number[] = [];

  get size(): number {
    return this.#keys.length;
  }

  /** The least key. */
  get least(): number {
    return this.#keys[0] ?? Number.POSITIVE_INFINITY;
  }

  push(key: number, value: number): void {
    let at = this.#keys.length;
    while (at > 0) {
      const parent = (at - 1) >> 1;
      const other = this.#keys[parent] as number;
      if (other <= key) break;
      this.#set(at, other, this.#values[parent] as number);
      at = parent;
    }
    this.#set(at, key, value);
  }

  /** Takes the value with the least key. There must be one. */
  pop(): number {
    const top = this.#values[0] as number;
    const key = this.#keys.pop() as number;
    const value = this.#values.pop() as number;
    const size = this.#keys.length;
    if (size === 0) return top;
    let at = 0;
    for (;;) {
      let child = 2 * at + 1;
      if (child >= size) break;
      if (child + 1 < size && (this.#keys[child + 1] as number) < (this.#keys[child] as number)) child++;
      if ((this.#keys[child] as number) >= key) break;
      this.#set(at, this.#keys[child] as number, this.#values[child] as number);
      at = child;
    }
    this.#set(at, key, value);
    return top;
  }

  #set(at: number, key: number, value: number): void {
    this.#keys[at] = key;
    this.#values[at] = value;
  }
}
