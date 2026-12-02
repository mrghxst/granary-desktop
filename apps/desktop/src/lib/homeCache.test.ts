import { expect, it, vi } from "vitest";
import { homeCache } from "./homeCache";

it("asks once per server until the session changes", async () => {
  const ask = vi.fn().mockResolvedValueOnce(true).mockResolvedValueOnce(false);
  expect(await homeCache.askOnce("markers", "s1", ask)).toBe(true);
  expect(await homeCache.askOnce("markers", "s1", ask)).toBe(true);
  expect(ask).toHaveBeenCalledTimes(1);
  // Another account signs in on the same server: the answer is asked again.
  homeCache.forget("s1");
  expect(await homeCache.askOnce("markers", "s1", ask)).toBe(false);
  expect(ask).toHaveBeenCalledTimes(2);
});

it("does not keep a failed ask", async () => {
  const ask = vi.fn().mockRejectedValueOnce(new Error("down")).mockResolvedValueOnce(true);
  expect(await homeCache.askOnce("together", "s2", ask)).toBe(false);
  expect(await homeCache.askOnce("together", "s2", ask)).toBe(true);
});
