import { useState } from "react";

/** A reported position this close to the target is the target. */
const NEAR_SECONDS = 1.5;
/** How long the bar waits for the player to report the new position once the seek was accepted. */
export const SEEK_GRACE_MS = 1500;

/**
 * The position a released seek bar shows until the player reports it; null when it shows the player's own position.
 * Without it the thumb falls back to the old position for the moment between release and the first new report.
 * Display only: it lets go when the position arrives, the seek fails, or the player settled somewhere else.
 */
export function useSeekHold(position: number, busy: boolean) {
  const [held, setHeld] = useState<{ target: number; expired: boolean } | null>(null);
  if (held && (Math.abs(position - held.target) <= NEAR_SECONDS || (held.expired && !busy))) setHeld(null);
  const hold = (target: number, seek: Promise<unknown>) => {
    const mine = { target, expired: false };
    setHeld(mine);
    seek.then(
      () =>
        setTimeout(() => {
          setHeld((h) => (h === mine ? { target, expired: true } : h));
        }, SEEK_GRACE_MS),
      () => {
        setHeld((h) => (h === mine ? null : h));
      },
    );
  };
  return [held?.target ?? null, hold] as const;
}
