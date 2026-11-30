import { useEffect, useRef } from "react";
import { catalog, type SubtitleAiJob } from "../lib/catalog";

export const JOB_POLL_MS = 3000;

/** Asks how far a translation on the server is until `jobId` is null, one question at a time. */
export function useTranslationJob(
  serverId: string,
  jobId: string | null,
  onJob: (job: SubtitleAiJob) => void,
  onError: (e: unknown) => void,
) {
  // The callers' functions change with every position update; the polling must not start over each time.
  const latest = useRef({ onJob, onError });
  useEffect(() => {
    latest.current = { onJob, onError };
  });
  useEffect(() => {
    if (!jobId) return;
    let alive = true;
    let asking = false;
    const id = setInterval(() => {
      // Two late answers would both say "completed".
      if (asking) return;
      asking = true;
      catalog
        .subtitleAiJob(serverId, jobId)
        .then((job) => {
          if (alive) latest.current.onJob(job);
        })
        .catch((e: unknown) => {
          if (alive) latest.current.onError(e);
        })
        .finally(() => {
          asking = false;
        });
    }, JOB_POLL_MS);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [serverId, jobId]);
}
