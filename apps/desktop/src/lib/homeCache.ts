/**
 * The home rows last loaded per server, in memory only: coming back to Home draws them at once and reloads them
 * behind (stale-while-revalidate). Forgotten when the session or profile changes, so one profile's rows never show
 * under another; nothing is written to disk. Yes/no answers asked once per server (what this account may do) are kept
 * and forgotten the same way.
 */
import type { Section } from "./catalog";

const rows = new Map<string, Section[]>();
const answers = new Map<string, Promise<boolean>>();

export const homeCache = {
  get: (serverId: string): Section[] | undefined => rows.get(serverId),
  set: (serverId: string, value: Section[]): void => {
    rows.set(serverId, value);
  },
  /** `ask` once per server and session; a failed ask answers `false` and is asked again next time. */
  askOnce: (kind: string, serverId: string, ask: (serverId: string) => Promise<boolean>): Promise<boolean> => {
    const key = `${serverId}/${kind}`;
    let answer = answers.get(key);
    if (!answer) {
      const asked: Promise<boolean> = ask(serverId).catch(() => {
        if (answers.get(key) === asked) answers.delete(key);
        return false;
      });
      answers.set(key, asked);
      answer = asked;
    }
    return answer;
  },
  forget: (serverId: string): void => {
    rows.delete(serverId);
    for (const key of answers.keys()) if (key.startsWith(`${serverId}/`)) answers.delete(key);
  },
};
