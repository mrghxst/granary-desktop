import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SEEK_GRACE_MS, useSeekHold } from "./useSeekHold";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const setup = () =>
  renderHook(({ position, busy }) => useSeekHold(position, busy), { initialProps: { position: 100, busy: false } });
const seek = async (h: ReturnType<typeof setup>, target: number, result: Promise<unknown>) => {
  await act(async () => {
    h.result.current[1](target, result);
    await Promise.resolve();
  });
};
const wait = () =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(SEEK_GRACE_MS);
  });

describe("useSeekHold", () => {
  it("keeps the target over late reports of the old position until the player arrives", async () => {
    const h = setup();
    await seek(h, 600, Promise.resolve());
    h.rerender({ position: 100.3, busy: false });
    expect(h.result.current[0]).toBe(600);
    h.rerender({ position: 600.1, busy: false });
    expect(h.result.current[0]).toBeNull();
    h.rerender({ position: 620, busy: false });
    expect(h.result.current[0]).toBeNull();
  });

  it("lets go when the seek fails", async () => {
    const h = setup();
    await seek(h, 600, Promise.reject(new Error("no")));
    expect(h.result.current[0]).toBeNull();
  });

  it("lets go when the player settled elsewhere, but waits while it is still loading", async () => {
    const h = setup();
    await seek(h, 600, Promise.resolve());
    h.rerender({ position: 100, busy: true });
    await wait();
    expect(h.result.current[0]).toBe(600);
    h.rerender({ position: 100, busy: false });
    expect(h.result.current[0]).toBeNull();
  });

  it("keeps the newer target when an older seek finishes", async () => {
    const h = setup();
    await seek(h, 600, Promise.resolve());
    await seek(h, 900, new Promise(() => undefined));
    await wait();
    expect(h.result.current[0]).toBe(900);
  });
});
