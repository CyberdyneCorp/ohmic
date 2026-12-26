/** A row of buttons with one tab stop: Tab reaches the row, and arrow keys go along it. */

const STEPS: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

export function rove(bar: HTMLElement): void {
  const buttons = [...bar.querySelectorAll<HTMLButtonElement>("button")];
  const makeStop = (stop: HTMLElement | undefined) => {
    for (const button of buttons) button.tabIndex = button === stop ? 0 : -1;
  };
  const next = (key: string, index: number): number | null => {
    if (key === "Home") return 0;
    if (key === "End") return buttons.length - 1;
    const step = STEPS[key];
    return step === undefined ? null : (index + step + buttons.length) % buttons.length;
  };
  bar.addEventListener("focusin", ({ target }) => {
    const button = buttons.find((one) => one === target);
    if (button) makeStop(button);
  });
  bar.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const index = buttons.findIndex((one) => one === event.target);
    const to = index < 0 ? null : next(event.key, index);
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  });
  makeStop(buttons[0]);
}
