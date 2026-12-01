import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { errorMessage } from "../lib/errors";
import { catalog, type Episode } from "../lib/catalog";
import { bumpRefresh } from "../lib/events";
import { defaultChoice, playRequest, resumePosition } from "../lib/play";
import { cachedQuality, quality } from "../lib/quality";
import { bookParts, partAt } from "../lib/audiobook";
import { applyTrackPicks } from "../lib/trackMemory";
import {
  IDLE_STATE,
  mediaLines,
  episodesAround,
  neighbours,
  player,
  type PlanInfo,
  type PlaybackContext,
  type PlayerState,
  type WindowState,
} from "../lib/player";
import { DEFAULT_SETTINGS, loadSettings, type Settings } from "../lib/settings";
import { SLEEP_OFF, sleepTick, stillWatchingDue, type SleepSetting } from "../lib/sleepTimer";
import { inWatchParty } from "../lib/together";
import { PlayerContext, type Launch, type PlayerApi, type PlayerError, type StartOptions } from "./context";

/** The launch screen gives up after this long even without a first frame (the controls' spinner takes over). */
const LAUNCH_TIMEOUT_MS = 30000;
/** Playing but the position has not moved yet: lift the launch screen after this long anyway. */
const FIRST_FRAME_GRACE_MS = 500;

export function PlayerProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<PlayerState>(IDLE_STATE);
  const [plan, setPlan] = useState<PlanInfo | null>(null);
  const [ctx, setCtx] = useState<PlaybackContext | null>(null);
  const [win, setWin] = useState<WindowState>({ fullscreen: false, mini: false });
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [error, setError] = useState<PlayerError | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [launch, setLaunch] = useState<Launch | null>(null);
  // The launch ends at the first frame of the new file, so it must first see this attempt leave the old state.
  const launchArmed = useRef(false);
  // Position when the new attempt first reported "playing": the window is see-through until mpv presents frames,
  // and a moving position is the sign it does.
  const firstPlaying = useRef<number | null>(null);
  const ctxRef = useRef(ctx);
  const activeRef = useRef(false);
  const autoplayCancelled = useRef(false);
  // Automatic next episodes in a row since the viewer last started something.
  const [automaticStarts, setAutomaticStarts] = useState(0);
  const automaticRef = useRef(0);
  const [sleep, setSleepState] = useState<SleepSetting>(SLEEP_OFF);
  const sleepRef = useRef(sleep);
  const setSleep = useCallback((s: SleepSetting) => {
    sleepRef.current = s;
    setSleepState(s);
  }, []);
  const settingsRef = useRef(settings);
  useEffect(() => {
    ctxRef.current = ctx;
    activeRef.current = state.active;
    settingsRef.current = settings;
  });

  // Counts starts and stops: a start that is no longer the latest is dropped before it reaches the player.
  const generation = useRef(0);
  const cancelStart = useCallback(() => {
    generation.current += 1;
    setLaunch(null);
  }, []);
  const stop = useCallback(() => {
    cancelStart();
    setSleep(SLEEP_OFF);
    return player.stop();
  }, [cancelStart, setSleep]);

  const startInner = useCallback(async (serverId: string, itemId: string, opts: StartOptions, live: () => boolean) => {
    const w = opts.watch ?? (await catalog.watch(serverId, itemId));
    const base = defaultChoice(w);
    let picked = opts.fileId ? w.versions.find((v) => v.file_id === opts.fileId) : undefined;
    let startAt = opts.startAt;
    // An audiobook's versions are its parts: the book position picks the part and the place in it.
    if (w.type === "audiobook" && !picked) {
      const at = opts.startAt ?? (opts.fromStart ? 0 : resumePosition(w));
      const { index, local } = partAt(bookParts(w.versions), at);
      picked = w.versions[index];
      startAt = local;
    }
    if (!live()) return true;
    const choice = opts.choice ?? (base && applyTrackPicks(serverId, w, picked ? { ...base, version: picked } : base));
    if (!choice) {
      setLaunch(null);
      return false;
    }
    const lines = mediaLines(w);
    setLaunch((l) =>
      l
        ? {
            ...l,
            title: l.title ?? lines.title,
            subtitle: l.subtitle ?? lines.subtitle ?? null,
            backdrop: l.backdrop ?? w.backdrop_url ?? null,
          }
        : l,
    );
    // An episode usually has no backdrop of its own: the series' one fills the launch screen instead of black.
    if (!w.backdrop_url && w.series_id) {
      const seriesId = w.series_id;
      void catalog
        .item(serverId, seriesId)
        .then((d) => {
          setLaunch((l) => (l?.serverId === serverId && !l.backdrop ? { ...l, backdrop: d.backdrop_url ?? null } : l));
        })
        .catch(() => undefined);
    }
    // Neighbouring episodes, settings and the subtitle appearance are independent: fetched together, not in turn.
    const seriesId = w.series_id;
    const seasonNumber = w.season_number;
    const [episodes, s, appearance] = await Promise.all([
      seriesId && seasonNumber != null
        ? episodesAround(
            w.content_id,
            seasonNumber,
            async () =>
              (await catalog.seasons(serverId, seriesId))
                .filter((x) => !x.is_specials)
                .map((x) => x.season_number)
                .sort((a, b) => a - b),
            (season) => catalog.episodes(serverId, seriesId, season),
          )
        : Promise.resolve<Episode[]>([]),
      loadSettings().catch(() => settingsRef.current),
      // The profile's subtitle appearance on this computer; without it the contract's default applies.
      catalog
        .subtitleAppearance(serverId)
        .then((a) => a.effective_value)
        .catch(() => ""),
    ]);
    const next: PlaybackContext = {
      serverId,
      watch: w,
      version: choice.version,
      audioIndex: choice.audioIndex,
      subtitleIndex: choice.subtitleIndex,
      episodes,
    };
    const near = neighbours(next);
    await player.subtitleStyle(appearance).catch(() => undefined);
    if (!live()) return true;
    const before = ctxRef.current;
    const keepAdjustments =
      before?.serverId === serverId &&
      (before.watch.content_id === w.content_id || (seriesId != null && before.watch.series_id === seriesId));
    setSettings(s);
    autoplayCancelled.current = false;
    setCtx(next);
    setPlan(null);
    setError(null);
    setToast(null);
    // The Streaming quality settings as last seen; refreshed for the next start without holding up this one.
    const prefs = cachedQuality(serverId);
    void quality.settings(serverId).catch(() => undefined);
    await catalog.play({
      ...playRequest(serverId, w, choice, opts.fromStart ?? false),
      quality: opts.quality ?? prefs.preferredQuality,
      maxBitrateKbps: prefs.maxBitrateKbps,
      ignoreLearnedLimit: prefs.bufferingMode === "never",
      ...(startAt !== undefined ? { startSeconds: Math.max(0, startAt) } : {}),
      ...mediaLines(w),
      hasPrevious: near.previous !== undefined,
      hasNext: near.next !== undefined,
      keepAdjustments,
    });
    return true;
  }, []);

  const start = useCallback(
    async (serverId: string, itemId: string, opts: StartOptions = {}) => {
      const mine = ++generation.current;
      const live = () => generation.current === mine;
      automaticRef.current = opts.automatic ? automaticRef.current + 1 : 0;
      setAutomaticStarts(automaticRef.current);
      // The timer runs on from one title to the next; "this episode" is over when the viewer picks something else.
      const picked = !opts.automatic && !opts.continuing;
      if (picked && (!activeRef.current || sleepRef.current.kind === "episode")) setSleep(SLEEP_OFF);
      launchArmed.current = false;
      firstPlaying.current = null;
      if (!opts.continuing) {
        setLaunch({ serverId, ...opts.art, backdrop: opts.art?.backdrop ?? opts.watch?.backdrop_url ?? null });
      }
      // Artwork for the launch screen from the item itself when the caller had none (rows, cards, next episode);
      // in parallel, never holding up playback.
      if (!opts.continuing && (!opts.art?.poster || !opts.art.logo)) {
        void catalog
          .item(serverId, itemId)
          .then((d) => {
            setLaunch((l) =>
              l?.serverId === serverId
                ? {
                    ...l,
                    title: l.title ?? d.title,
                    backdrop: l.backdrop ?? d.backdrop_url ?? null,
                    logo: l.logo ?? d.logo_url ?? null,
                    poster: l.poster ?? d.poster_url ?? null,
                  }
                : l,
            );
          })
          .catch(() => undefined);
      }
      try {
        return await startInner(serverId, itemId, opts, live);
      } catch (e) {
        // Stopped by the viewer, or another title was started instead.
        if (!live()) return true;
        setLaunch(null);
        throw e;
      }
    },
    [startInner, setSleep],
  );

  const startRef = useRef(start);
  const { t } = useTranslation();
  const tRef = useRef(t);
  useEffect(() => {
    startRef.current = start;
    tRef.current = t;
  });

  useEffect(() => {
    // Nobody pressed Play here: a failure is told, not thrown.
    const goOn = (serverId: string, itemId: string, opts: StartOptions) => {
      void startRef.current(serverId, itemId, opts).then(
        (ok) => {
          if (!ok) setToast(tRef.current("item.noVersions"));
        },
        (e: unknown) => {
          setToast(errorMessage(tRef.current, e));
        },
      );
    };
    const unlisten = [
      player.onState(setState),
      player.onWindow(setWin),
      player.onMediaKey((k) => {
        if (k !== "stop") return;
        cancelStart();
        setSleep(SLEEP_OFF);
      }),
      player.onNotice((n) => {
        switch (n.kind) {
          case "plan":
            setPlan(n);
            break;
          case "error":
            if (n.fatal) {
              setError({ code: n.code, message: n.message });
              setLaunch(null);
              setSleep(SLEEP_OFF);
            } else setToast(errorMessage(tRef.current, n));
            break;
          case "ended": {
            // Autoplay: the next episode starts right away when the file ends (the countdown card may have run).
            const c = ctxRef.current;
            // An audiobook goes on with its next part.
            if (c?.watch.type === "audiobook") {
              const versions = c.watch.versions;
              const i = versions.findIndex((v) => v.file_id === c.version.file_id);
              const next = i >= 0 ? versions[i + 1] : undefined;
              if (next) {
                goOn(c.serverId, c.watch.content_id, {
                  watch: c.watch,
                  fileId: next.file_id,
                  startAt: 0,
                  continuing: true,
                });
              } else setSleep(SLEEP_OFF);
              bumpRefresh();
              break;
            }
            const nextEp = neighbours(c).next;
            // The sleep timer set to this episode, or "Are you still watching?" being due, ends the run here.
            const sleepNow = sleepRef.current.kind === "episode";
            const asking = stillWatchingDue(automaticRef.current, settingsRef.current.player.stillWatchingAfter);
            if (
              c &&
              nextEp &&
              settingsRef.current.player.autoplayNext &&
              !autoplayCancelled.current &&
              !sleepNow &&
              !asking &&
              !inWatchParty()
            ) {
              goOn(c.serverId, nextEp.content_id, { automatic: true });
            } else setSleep(SLEEP_OFF);
            bumpRefresh();
            break;
          }
          case "stopped":
            // The sleep timer stays: this comes before "ended" too, and between two episodes.
            setLaunch(null);
            bumpRefresh();
            break;
          case "progress":
            break;
        }
      }),
    ];
    void player
      .state()
      .then(setState)
      .catch(() => undefined);
    void player
      .window()
      .then(setWin)
      .catch(() => undefined);
    return () => {
      unlisten.forEach((p) => {
        void p.then((u) => {
          u();
        });
      });
    };
  }, [setSleep, cancelStart]);

  // The sleep timer counts down while the video plays and pauses it when it runs out.
  const sleepCounting = sleep.kind === "time" && state.active && state.phase === "playing";
  useEffect(() => {
    if (!sleepCounting) return;
    let last = Date.now();
    const id = setInterval(() => {
      const now = Date.now();
      const { next, expired } = sleepTick(sleepRef.current, now - last);
      last = now;
      setSleep(next);
      if (expired) {
        void player.pause(true).catch(() => undefined);
        setToast(tRef.current("player.sleepPaused"));
      }
    }, 1000);
    return () => {
      clearInterval(id);
    };
  }, [sleepCounting, setSleep]);

  // The page turns transparent while a playback attempt runs, so the native video window below shows through.
  useEffect(() => {
    const root = document.documentElement;
    if (state.active) root.dataset.videoActive = "true";
    else delete root.dataset.videoActive;
  }, [state.active]);

  // First frame of the new attempt: the state went through loading (or idle) and now plays or sits paused.
  useEffect(() => {
    if (!launch) return;
    const { phase } = state;
    if (phase === "loading" || phase === "idle") {
      launchArmed.current = true;
      firstPlaying.current = null;
      return;
    }
    if (phase === "playing" && firstPlaying.current === null) firstPlaying.current = state.position;
    const shown =
      launchArmed.current &&
      !state.buffering &&
      (phase === "paused" ||
        (phase === "playing" && firstPlaying.current !== null && state.position > firstPlaying.current + 0.04));
    if (shown) setLaunch(null);
  }, [launch, state]);
  // Playing without position updates (a still or a slow first report): do not hold the card for long.
  const playingNow = launch !== null && state.phase === "playing" && !state.buffering;
  useEffect(() => {
    if (!playingNow) return;
    const id = setTimeout(() => {
      if (launchArmed.current) setLaunch(null);
    }, FIRST_FRAME_GRACE_MS);
    return () => {
      clearTimeout(id);
    };
  }, [playingNow]);
  useEffect(() => {
    if (!launch) return;
    const id = setTimeout(() => {
      setLaunch(null);
    }, LAUNCH_TIMEOUT_MS);
    return () => {
      clearTimeout(id);
    };
  }, [launch]);

  const api = useMemo<PlayerApi>(
    () => ({
      state,
      plan,
      ctx,
      window: win,
      settings,
      error,
      toast,
      launch,
      showToast: setToast,
      start,
      stop,
      updateCtx: (patch) => {
        setCtx((c) => (c ? { ...c, ...patch } : c));
      },
      setWindow: setWin,
      dismissError: () => {
        setError(null);
      },
      cancelAutoplay: () => {
        autoplayCancelled.current = true;
      },
      sleep,
      setSleep,
      stillWatchingDue: stillWatchingDue(automaticStarts, settings.player.stillWatchingAfter),
    }),
    [state, plan, ctx, win, settings, error, toast, launch, start, stop, sleep, setSleep, automaticStarts],
  );

  return <PlayerContext.Provider value={api}>{children}</PlayerContext.Provider>;
}
