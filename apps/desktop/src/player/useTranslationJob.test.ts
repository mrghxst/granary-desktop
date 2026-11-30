import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { catalog, type SubtitleAiJob } from "../lib/catalog";
import { JOB_POLL_MS, useTranslationJob } from "./useTranslationJob";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("asks one question at a time, and keeps asking while the caller renders again", async () => {
  const answers: ((j: SubtitleAiJob) => void)[] = [];
  const ask = vi.spyOn(catalog, "subtitleAiJob").mockImplementation(() => new Promise((r) => answers.push(r)));
  const onJob = vi.fn();
  const h = renderHook(() => {
    useTranslationJob(
      "srv",
      "j1",
      (j) => {
        onJob(j);
      },
      () => undefined,
    );
  });
  // Position updates render the player four times a second.
  const pass = async (ms: number) => {
    for (let t = 0; t < ms; t += 250) {
      h.rerender();
      await act(() => vi.advanceTimersByTimeAsync(250));
    }
  };
  await pass(JOB_POLL_MS * 4);
  expect(ask).toHaveBeenCalledTimes(1);
  await act(async () => {
    answers[0]?.({ status: "completed" } as SubtitleAiJob);
    await Promise.resolve();
  });
  expect(onJob).toHaveBeenCalledTimes(1);
  await pass(JOB_POLL_MS);
  expect(ask).toHaveBeenCalledTimes(2);
  h.unmount();
});
