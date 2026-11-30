import { act, fireEvent, render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "../i18n";
import { catalog, type WatchDetail } from "../lib/catalog";
import { player } from "../lib/player";
import { type PlayerApi, usePlayer } from "./context";
import { LaunchScreen } from "./LaunchScreen";
import { PlayerProvider } from "./PlayerProvider";

const watch = (id: string) =>
  ({
    content_id: id,
    title: id,
    type: "movie",
    versions: [{ file_id: `${id}-f`, container: "mkv", audio_tracks: [], subtitle_tracks: [] }],
  }) as unknown as WatchDetail;

let api: PlayerApi;
function Probe() {
  const player = usePlayer();
  useEffect(() => {
    api = player;
  });
  return <LaunchScreen launch={player.launch} onCancel={() => void player.stop()} />;
}

/** Answers of `catalog.watch`, by title, released by the test. */
let answer: Record<string, () => void>;
const play = vi.spyOn(catalog, "play");
const stopHost = vi.spyOn(player, "stop");

beforeEach(() => {
  answer = {};
  play.mockResolvedValue(null);
  stopHost.mockResolvedValue(null);
  vi.spyOn(catalog, "watch").mockImplementation(
    (_, id) =>
      new Promise((resolve) => {
        answer[id] = () => {
          resolve(watch(id));
        };
      }),
  );
  vi.spyOn(catalog, "item").mockRejectedValue(new Error("no artwork"));
  render(
    <PlayerProvider>
      <Probe />
    </PlayerProvider>,
  );
});
afterEach(() => {
  vi.clearAllMocks();
});

const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));

describe("starting playback", () => {
  it("plays when nothing stops it", async () => {
    let done: Promise<boolean> | undefined;
    act(() => {
      done = api.start("srv", "one");
    });
    answer.one?.();
    await settle();
    expect(await done).toBe(true);
    expect(play).toHaveBeenCalledTimes(1);
  });

  it("is cancelled with Back on the launch screen", async () => {
    let done: Promise<boolean> | undefined;
    act(() => {
      done = api.start("srv", "one");
    });
    fireEvent.click(screen.getByRole("button"));
    expect(api.launch).toBeNull();
    expect(stopHost).toHaveBeenCalledTimes(1);
    answer.one?.();
    await settle();
    // Not an error, and not "no playable file".
    expect(await done).toBe(true);
    expect(play).not.toHaveBeenCalled();
  });

  it("gives way to a later start", async () => {
    act(() => {
      void api.start("srv", "one");
    });
    act(() => {
      void api.start("srv", "two");
    });
    answer.two?.();
    await settle();
    answer.one?.();
    await settle();
    expect(play).toHaveBeenCalledTimes(1);
    expect(play.mock.calls[0]?.[0]).toMatchObject({ itemId: "two" });
  });

  it("hides the failure of a start the viewer cancelled, and shows any other", async () => {
    play.mockRejectedValue(Object.assign(new Error("stopped"), { code: "internal" }));
    let done: Promise<boolean> | undefined;
    act(() => {
      done = api.start("srv", "one");
    });
    answer.one?.();
    await Promise.resolve();
    await act(async () => {
      await api.stop();
    });
    expect(await done).toBe(true);
    act(() => {
      done = api.start("srv", "two");
      done.catch(() => undefined);
    });
    answer.two?.();
    await settle();
    await expect(done).rejects.toThrow("stopped");
  });
});
