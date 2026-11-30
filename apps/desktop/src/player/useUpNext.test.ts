import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useUpNext } from "./useUpNext";

const base = {
  nextId: "e2" as string | undefined,
  markers: [],
  position: 0,
  duration: 1000,
  playing: true,
  autoplay: true,
  stillWatchingDue: false,
  sleepAfterEpisode: false,
  start: vi.fn(),
};
const setup = (over: Partial<typeof base>) => {
  const start = vi.fn();
  const h = renderHook((props: typeof base) => useUpNext(props), { initialProps: { ...base, start, ...over } });
  const at = (position: number, more = {}) => {
    h.rerender({ ...base, start, ...over, position, ...more });
  };
  return { h, start, at };
};

describe("useUpNext", () => {
  it("counts down in media time and starts the next episode once", () => {
    const { h, start, at } = setup({});
    expect(h.result.current.inWindow).toBe(false);
    at(981);
    expect(h.result.current).toMatchObject({ counting: true, remaining: 10 });
    at(985, { playing: false });
    expect(h.result.current).toMatchObject({ counting: true, remaining: 6 });
    at(991);
    at(992);
    expect(start).toHaveBeenCalledTimes(1);
    expect(start).toHaveBeenCalledWith("e2");
  });

  it("does nothing more once cancelled", () => {
    const { h, start, at } = setup({ position: 981 });
    act(() => {
      h.result.current.cancel();
    });
    expect(h.result.current.counting).toBe(false);
    at(995);
    expect(start).not.toHaveBeenCalled();
  });

  it("asks instead when the viewer may be asleep, and stays quiet for the sleep timer", () => {
    expect(setup({ position: 985, stillWatchingDue: true }).h.result.current).toMatchObject({
      asking: true,
      counting: false,
    });
    expect(setup({ position: 985, stillWatchingDue: true, sleepAfterEpisode: true }).h.result.current).toMatchObject({
      asking: false,
      counting: false,
      inWindow: true,
    });
    expect(setup({ position: 985, autoplay: false }).h.result.current.counting).toBe(false);
    expect(setup({ position: 985, nextId: undefined }).h.result.current.counting).toBe(false);
  });
});
