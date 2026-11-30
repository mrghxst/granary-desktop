import { useEffect, useRef, useState } from "react";
import { UP_NEXT_SECONDS, upNextAnchorFor, upNextRemaining, upNextStart } from "../lib/player";

/**
 * Up next: from the credits marker (or 20 s before the end) a countdown in media time starts the next episode, so it
 * pauses with the video. It always ends at least 2 s before the file does.
 * The countdown is anchored where it was first seen while playing, so a file that starts inside the window (a resume
 * point in the credits, a stale position right after a file switch) still gets the full countdown.
 */
export function useUpNext({
  nextId,
  markers,
  position,
  duration,
  playing,
  autoplay,
  stillWatchingDue,
  sleepAfterEpisode,
  start,
}: {
  /** The next episode, when there is one. */
  nextId: string | undefined;
  markers: Parameters<typeof upNextStart>[0];
  position: number;
  duration: number;
  playing: boolean;
  autoplay: boolean;
  /** "Are you still watching?" holds the next episode back, and asks. */
  stillWatchingDue: boolean;
  /** So does the sleep timer set to this episode, without asking. */
  sleepAfterEpisode: boolean;
  start: (contentId: string) => void;
}) {
  const [cancelled, setCancelled] = useState(false);
  const fired = useRef(false);
  const from = upNextStart(markers, duration);
  const inWindow = position >= from && position < duration;
  const wanted = nextId !== undefined && autoplay && !cancelled && inWindow;
  const held = stillWatchingDue || sleepAfterEpisode;
  const [anchor, setAnchor] = useState<number | null>(null);
  const anchorNow = upNextAnchorFor(anchor, wanted && !held && playing && duration > 60, position, from);
  if (anchorNow !== anchor) setAnchor(anchorNow);
  const counting = wanted && !held && anchorNow !== null;
  const asking = wanted && stillWatchingDue && !sleepAfterEpisode && duration > 60;
  const remaining = counting ? upNextRemaining(anchorNow, position) : UP_NEXT_SECONDS;
  useEffect(() => {
    if (!counting || remaining > 0 || !nextId || fired.current) return;
    fired.current = true;
    start(nextId);
  }, [counting, remaining, nextId, start]);
  return {
    /** The last stretch of the file. */
    inWindow,
    counting,
    /** The viewer is asked whether they are still watching. */
    asking,
    /** Seconds left on the countdown. */
    remaining,
    cancel: () => {
      setCancelled(true);
    },
  };
}
