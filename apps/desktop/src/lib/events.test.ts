import { renderHook, act } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { bumpRefresh, useRefreshTick } from "./events";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});
const pass = (ms: number) => {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
};

it("refreshes during steady events, but not for each of them, and at once for the viewer", () => {
  pass(60_000);
  const { result } = renderHook(() => useRefreshTick());
  const start = result.current;
  for (let i = 0; i < 100; i++) {
    bumpRefresh(400, 5000);
    pass(100);
  }
  // 10 s of events: once early, then every 5 s.
  expect(result.current - start).toBe(2);
  pass(10_000);
  expect(result.current - start).toBe(3);
  bumpRefresh(0);
  pass(0);
  expect(result.current - start).toBe(4);
});
