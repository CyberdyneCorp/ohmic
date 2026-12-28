import { expect, test, vi } from "vitest";
import { PAUSES, persistently } from "./retry";

test("a download that fails is tried again, but not for ever", async () => {
  vi.useFakeTimers();
  const load = vi.fn(async () => "here").mockRejectedValueOnce(new Error("network changed"));
  const loaded = persistently(load);
  await vi.runAllTimersAsync();
  expect(await loaded).toBe("here");
  expect(load).toHaveBeenCalledTimes(2);

  const never = vi.fn(() => Promise.reject(new Error("no connection")));
  const failed = expect(persistently(never)).rejects.toThrow("no connection");
  await vi.runAllTimersAsync();
  await failed;
  expect(never).toHaveBeenCalledTimes(PAUSES.length + 1);
  vi.useRealTimers();
});
