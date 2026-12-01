import { useCallback, useEffect, useRef, useState } from "react";
import { player } from "../lib/player";

const HIDE_PLAYING_MS = 2500;
/** With the pointer resting on the seek bar (waiting for a preview, reading the time) the controls stay this long. */
const HIDE_ON_BAR_MS = 20000;
/** How long a new skip or next-episode prompt shows by itself while the controls are hidden. */
const PROMPT_POP_MS = 8000;
/** OLED: static controls do not stay on a paused picture for long either. */
const HIDE_PAUSED_MS = 30000;
/** A paused picture dims the controls first. */
const DIM_PAUSED_MS = 8000;

/**
 * When the controls show. The WebView overlay is hidden with them (independent flip for the video, ADR-0003), but
 * stays up while the player is loading or buffering so the spinner says why the picture stopped, as in other players.
 * It also comes back with every new file (the controls remount per file while the previous one may have hidden the
 * overlay), so the launch screen covers the transparent window instead of showing the desktop through it.
 * A skip or next-episode prompt that just became available pops up on its own for a few seconds (the up-next countdown
 * for as long as it runs), even with the controls hidden, so the viewer sees that skipping is possible.
 */
export function useControlsHiding({
  active,
  paused,
  loading,
  launching,
  keepVisible,
  onBar,
  prompt,
  message,
}: {
  active: boolean;
  paused: boolean;
  loading: boolean;
  launching: boolean;
  /** Something is open over the picture. */
  keepVisible: boolean;
  /** The pointer is on the seek bar. */
  onBar: boolean;
  /** The prompt on screen, if any; `up-next` stays for as long as it runs. */
  prompt: string | null;
  /** A message is on screen. */
  message: boolean;
}) {
  const [visible, setVisible] = useState(true);
  const [dimmed, setDimmed] = useState(false);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const dimTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const visibleRef = useRef(visible);
  useEffect(() => {
    visibleRef.current = visible;
  });

  const schedule = useCallback(() => {
    if (hideTimer.current !== undefined) clearTimeout(hideTimer.current);
    hideTimer.current = undefined;
    if (dimTimer.current !== undefined) clearTimeout(dimTimer.current);
    dimTimer.current = undefined;
    if (keepVisible) return;
    if (paused) {
      dimTimer.current = setTimeout(() => {
        setDimmed(true);
      }, DIM_PAUSED_MS);
    }
    hideTimer.current = setTimeout(
      () => {
        setVisible(false);
      },
      paused ? HIDE_PAUSED_MS : onBar ? HIDE_ON_BAR_MS : HIDE_PLAYING_MS,
    );
  }, [keepVisible, paused, onBar]);

  /** Input: show the controls and start over. */
  const poke = useCallback(() => {
    if (!visibleRef.current) {
      setVisible(true);
      void player.overlay(true).catch(() => undefined);
    }
    setDimmed(false);
    schedule();
  }, [schedule]);

  useEffect(() => {
    if (!active) return;
    schedule();
    return () => {
      if (hideTimer.current !== undefined) clearTimeout(hideTimer.current);
      if (dimTimer.current !== undefined) clearTimeout(dimTimer.current);
    };
  }, [active, schedule]);

  const [expired, setExpired] = useState<string | null>(null);
  const popped = prompt !== null && (prompt === "up-next" || expired !== prompt);
  useEffect(() => {
    if (prompt === null || prompt === "up-next") return;
    const id = setTimeout(() => {
      setExpired(prompt);
    }, PROMPT_POP_MS);
    return () => {
      clearTimeout(id);
    };
  }, [prompt]);
  useEffect(() => {
    if (!active) return;
    void player.overlay(visible || loading || launching || popped || message).catch(() => undefined);
  }, [active, visible, loading, launching, popped, message]);

  return { visible, dimmed, poke };
}
