import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "../i18n";
import { catalog, type WatchDetail } from "../lib/catalog";
import { player, type PlayerNotice } from "../lib/player";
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

describe("the sleep timer and adjustments from one episode to the next", () => {
  let notice: (n: PlayerNotice) => void;
  const onNotice = vi.spyOn(player, "onNotice");
  const episodes = ["e1", "e2"].map((id) => ({ content_id: id })) as never;

  async function playing(type = "episode") {
    cleanup();
    onNotice.mockImplementation((f) => {
      notice = f;
      return Promise.resolve(() => undefined);
    });
    vi.spyOn(catalog, "watch").mockImplementation((_, id) =>
      Promise.resolve({
        ...watch(id),
        type,
        series_id: "s",
        season_number: 1,
        episode_number: 1,
        versions: ["f1", "f2"].map((f) => ({ ...watch(id).versions[0], file_id: f })),
      } as unknown as WatchDetail),
    );
    vi.spyOn(catalog, "seasons").mockResolvedValue([]);
    vi.spyOn(catalog, "episodes").mockResolvedValue(episodes);
    render(
      <PlayerProvider>
        <Probe />
      </PlayerProvider>,
    );
    await act(async () => {
      await api.start("srv", "e1", { fileId: "f1" });
    });
    await settle();
  }
  /** The file ended: the host says both, in this order. */
  const end = async () => {
    act(() => {
      notice({ kind: "stopped", outcome: null });
      notice({ kind: "ended" });
    });
    await settle();
  };

  it("stops after this episode, once", async () => {
    await playing();
    act(() => {
      api.setSleep({ kind: "episode" });
    });
    await end();
    expect(play).toHaveBeenCalledTimes(1);
    expect(api.sleep.kind).toBe("off");
  });

  it("runs on into the next episode, with the viewer's adjustments", async () => {
    await playing();
    act(() => {
      api.setSleep({ kind: "time", remainingMs: 3_600_000 });
    });
    await end();
    expect(play).toHaveBeenCalledTimes(2);
    expect(play.mock.calls.map((c) => c[0].keepAdjustments)).toEqual([false, true]);
    expect(api.sleep.kind).toBe("time");
    await act(async () => {
      await api.stop();
    });
    expect(api.sleep.kind).toBe("off");
  });

  it("runs on into an audiobook's next part", async () => {
    await playing("audiobook");
    act(() => {
      api.setSleep({ kind: "time", remainingMs: 3_600_000 });
    });
    await end();
    expect(play.mock.calls[1]?.[0]).toMatchObject({ fileId: "f2", keepAdjustments: true });
    expect(api.sleep.kind).toBe("time");
    await end();
    expect(api.sleep.kind).toBe("off");
  });

  it("says when the next episode could not start", async () => {
    await playing();
    play.mockRejectedValue(Object.assign(new Error("gone"), { code: "unreachable", message: "gone" }));
    await end();
    expect(api.toast).toBeTruthy();
  });
});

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
