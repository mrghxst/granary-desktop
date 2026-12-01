import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { player } from "../lib/player";
import { useControlsHiding } from "./useControlsHiding";

const base = {
  active: true,
  paused: false,
  loading: false,
  launching: false,
  keepVisible: false,
  onBar: false,
  prompt: null as string | null,
  message: false,
};
const overlay = vi.spyOn(player, "overlay");
const shown = () => overlay.mock.lastCall?.[0];
const pass = (ms: number) => {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
};
const setup = (over: Partial<typeof base> = {}) =>
  renderHook((props: typeof base) => useControlsHiding(props), { initialProps: { ...base, ...over } });

beforeEach(() => {
  vi.useFakeTimers();
  overlay.mockReset().mockResolvedValue(null);
});
afterEach(() => {
  vi.useRealTimers();
});

describe("useControlsHiding", () => {
  it("hides the controls and the overlay while playing, and input brings them back", () => {
    const h = setup();
    expect(shown()).toBe(true);
    pass(2500);
    expect(h.result.current.visible).toBe(false);
    expect(shown()).toBe(false);
    act(() => {
      h.result.current.poke();
    });
    expect(h.result.current.visible).toBe(true);
    expect(shown()).toBe(true);
  });

  it("keeps the overlay up while a message shows", () => {
    const h = setup({ message: true });
    pass(60000);
    expect(shown()).toBe(true);
    h.rerender({ ...base });
    expect(shown()).toBe(false);
  });

  it("stays longer on the seek bar, and while a menu is open", () => {
    const bar = setup({ onBar: true });
    const menu = setup({ keepVisible: true });
    pass(19000);
    expect(bar.result.current.visible).toBe(true);
    pass(60000);
    expect(bar.result.current.visible).toBe(false);
    expect(menu.result.current.visible).toBe(true);
  });

  it("dims a paused picture, then hides", () => {
    const h = setup({ paused: true });
    pass(8000);
    expect(h.result.current).toMatchObject({ visible: true, dimmed: true });
    pass(22000);
    expect(h.result.current.visible).toBe(false);
  });

  it("keeps the overlay up while loading, and for a prompt that just came", () => {
    const h = setup();
    pass(2500);
    h.rerender({ ...base, loading: true });
    expect(shown()).toBe(true);
    h.rerender({ ...base, prompt: "skip:90" });
    expect(shown()).toBe(true);
    pass(8000);
    expect(shown()).toBe(false);
    h.rerender({ ...base, prompt: "up-next" });
    pass(60000);
    expect(shown()).toBe(true);
  });
});
