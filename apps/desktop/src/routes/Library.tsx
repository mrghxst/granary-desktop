import { ArrowLeft, ArrowUp, Check, ChevronDown, Layers, Search, Shuffle, SlidersHorizontal } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams, useSearchParams } from "react-router";
import { Popover } from "../components/Popover";
import { PosterCard } from "../components/PosterCard";
import { Row } from "../components/Row";
import { Alert, Button } from "../components/ui";
import {
  artwork,
  catalog,
  type CatalogItem,
  type CatalogQuery,
  type CollectionCard,
  type FilterRule,
  type PageInfo,
} from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { retryLoads, useRefreshTick } from "../lib/events";
import { goReauth, needsReauth } from "../lib/nav";
import { silo } from "../lib/silo";
import { useLoad } from "../lib/useLoad";
import { usePlay } from "../lib/usePlay";

/** Sort fields from the catalog filters document (docs/research/silo-api.md §4.2). */
const SORTS = ["title", "-added_at", "-release_date", "-year", "-rating", "runtime", "random"] as const;
type Sort = (typeof SORTS)[number];
const PAGE = 60;
const LETTERS = ["#", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("")];
const DECADES = [2020, 2010, 2000, 1990, 1980, 1970, 1960, 1950] as const;

interface Page {
  items: CatalogItem[];
  page?: PageInfo | null;
  total?: number;
}

/**
 * A poster grid that loads the next page when its end scrolls into view (a button where IntersectionObserver is
 * missing). `loadKey` identifies the list; a new key starts over.
 */
export function PagedGrid({
  serverId,
  loadKey,
  fetchPage,
  emptyText,
  showCount = true,
  refresh = 0,
}: {
  serverId: string;
  loadKey: string | null;
  fetchPage: (cursor: string | null) => Promise<Page>;
  emptyText: string;
  showCount?: boolean;
  /** A new value reads the pages shown so far again, in place. */
  refresh?: number;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  // Further pages shown for the key, so a refresh reads as many again.
  const shown = useRef<{ key: string | null; pages: number }>({ key: null, pages: 0 });
  const first = useLoad<Page>(
    loadKey,
    async () => {
      let page = await fetchPage(null);
      const items = [...page.items];
      for (let n = shown.current.key === loadKey ? shown.current.pages : 0; n > 0 && page.page?.has_more; n--) {
        page = await fetchPage(page.page.next_cursor ?? null);
        items.push(...page.items);
      }
      return { ...page, items };
    },
    refresh,
  );
  // Everything below belongs to one first load (`base`); a new key or a refresh starts over.
  const base = first.data;
  const [more, setMore] = useState<{ base: Page; items: CatalogItem[]; cursor: string | null } | null>(null);
  const [moreFailed, setMoreFailed] = useState<{ base: Page; error: unknown } | null>(null);
  const [loadingBase, setLoadingBase] = useState<Page | null>(null);
  const busy = useRef<Page | null>(null);
  const sentinel = useRef<HTMLDivElement>(null);
  const { play } = usePlay(serverId);

  useEffect(() => {
    if (needsReauth(first.error)) goReauth(navigate, serverId, first.error);
  }, [first.error, navigate, serverId]);

  const extra = more !== null && more.base === base ? more : null;
  const moreError = moreFailed !== null && moreFailed.base === base ? moreFailed.error : null;
  const loading = loadingBase !== null && loadingBase === base;
  const items = base ? [...base.items, ...(extra?.items ?? [])] : undefined;
  const firstCursor = base?.page?.has_more ? (base.page.next_cursor ?? null) : null;
  const cursor = extra ? extra.cursor : firstCursor;
  const total = base?.total ?? items?.length ?? 0;
  const failure = first.error ?? moreError;
  const error = failure && !needsReauth(failure) ? errorMessage(t, failure) : null;

  const loadMore = useCallback(async () => {
    if (!cursor || !base || busy.current === base) return;
    busy.current = base;
    setLoadingBase(base);
    try {
      const page = await fetchPage(cursor);
      shown.current = { key: loadKey, pages: (shown.current.key === loadKey ? shown.current.pages : 0) + 1 };
      setMore({
        base,
        items: [...(extra?.items ?? []), ...page.items],
        cursor: page.page?.has_more ? (page.page.next_cursor ?? null) : null,
      });
      setMoreFailed(null);
    } catch (e) {
      if (needsReauth(e)) goReauth(navigate, serverId, e);
      else setMoreFailed({ base, error: e });
    } finally {
      if (busy.current === base) busy.current = null;
      setLoadingBase((b) => (b === base ? null : b));
    }
  }, [base, cursor, extra, fetchPage, loadKey, navigate, serverId]);

  const observe = typeof IntersectionObserver !== "undefined";
  useEffect(() => {
    const el = sentinel.current;
    if (!observe || !el || !cursor || moreError) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) void loadMore();
      },
      { rootMargin: "1200px 0px" },
    );
    io.observe(el);
    return () => {
      io.disconnect();
    };
  }, [observe, cursor, loadMore, moreError]);

  return (
    <div className="flex flex-col gap-6">
      {error ? (
        <Alert
          onRetry={
            first.error
              ? retryLoads
              : () => {
                  void loadMore();
                }
          }
        >
          {error}
        </Alert>
      ) : null}
      {items === undefined && loadKey && !error ? <GridSkeleton /> : null}
      {items?.length === 0 ? <p className="text-muted-foreground">{emptyText}</p> : null}
      {items && items.length > 0 ? (
        <>
          {showCount ? <p className="text-sm text-muted-foreground">{t("browse.count", { count: total })}</p> : null}
          <div className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-x-4 gap-y-6">
            {items.map((item) => (
              <PosterCard
                key={item.content_id}
                serverId={serverId}
                item={item}
                onPlay={(i, o) => void play(i.play_content_id ?? i.content_id, o)}
              />
            ))}
          </div>
        </>
      ) : null}
      {cursor ? (
        <div ref={sentinel} className="flex justify-center py-4">
          {observe ? (
            loading ? (
              <span className="size-5 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-foreground" />
            ) : null
          ) : (
            <Button variant="secondary" disabled={loading} onClick={() => void loadMore()}>
              {loading ? t("status.loading") : t("browse.more")}
            </Button>
          )}
        </div>
      ) : null}
    </div>
  );
}

function GridSkeleton() {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-x-4 gap-y-6" aria-hidden>
      {Array.from({ length: 12 }, (_, i) => (
        <div key={i} className="aspect-[2/3] animate-pulse rounded-xl bg-surface-raised/60" />
      ))}
    </div>
  );
}

/** A grid of catalog items, used by the library, search and person pages. */
export function ItemGrid({
  serverId,
  query,
  emptyText,
  nonce = 0,
  refresh = 0,
}: {
  serverId: string;
  query: CatalogQuery | null;
  emptyText: string;
  /** A new value reloads the same query ("random" sorts again server-side). */
  nonce?: number;
  /** A new value reads the list again in place (live updates). */
  refresh?: number;
}) {
  const key = query ? `${serverId}|${String(nonce)}|${JSON.stringify(query)}` : null;
  const fetchPage = useCallback(
    (cursor: string | null) =>
      query
        ? catalog.browse(serverId, { ...query, limit: PAGE, ...(cursor ? { cursor } : {}) })
        : Promise.reject(new Error("no query")),
    [serverId, query],
  );
  return <PagedGrid serverId={serverId} loadKey={key} fetchPage={fetchPage} emptyText={emptyText} refresh={refresh} />;
}

/* ---------------------------------------------------------------- tabs */

function Recommended({ serverId, libraryId }: { serverId: string; libraryId: string }) {
  const { t } = useTranslation();
  const refresh = useRefreshTick();
  const { data, error } = useLoad(
    `${serverId}/${libraryId}/sections`,
    () => catalog.librarySections(serverId, libraryId),
    refresh,
  );
  const { play } = usePlay(serverId);
  if (error) return <Alert onRetry={retryLoads}>{errorMessage(t, error)}</Alert>;
  if (!data) return <GridSkeleton />;
  const rows = data.filter((s) => s.items.length > 0);
  if (rows.length === 0) return <p className="text-muted-foreground">{t("browse.emptyLibrary")}</p>;
  return (
    <div className="flex flex-col gap-10">
      {rows.map((s) => {
        const wide = s.section_type === "continue_watching" || s.items.every((i) => i.type === "episode");
        return (
          <Row key={s.id} title={s.title}>
            {s.items.map((i) => (
              <PosterCard
                key={i.content_id}
                serverId={serverId}
                item={i}
                wide={wide}
                onPlay={(x, o) => void play(x.play_content_id ?? x.content_id, o)}
              />
            ))}
          </Row>
        );
      })}
    </div>
  );
}

function Collections({ serverId, libraryId }: { serverId: string; libraryId: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { data, error } = useLoad(`${serverId}/${libraryId}/collections`, () =>
    catalog.libraryCollections(serverId, libraryId),
  );
  const [params, setParams] = useSearchParams();
  const openId = params.get("c");
  const open = openId ? data?.find((c) => c.id === openId) : undefined;
  const fetchPage = useCallback(
    (cursor: string | null) =>
      open ? catalog.collectionItems(serverId, libraryId, open.id, cursor) : Promise.reject(new Error("none")),
    [serverId, libraryId, open],
  );

  if (open) {
    return (
      <div className="flex flex-col gap-5">
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={() => void navigate(-1)}
            aria-label={t("browse.backToCollections")}
            className="flex size-9 items-center justify-center rounded-full border border-border hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-ring"
          >
            <ArrowLeft className="size-4" />
          </button>
          <h2 className="text-xl font-semibold tracking-tight">{open.title}</h2>
          <span className="text-sm text-muted-foreground">{t("browse.count", { count: open.item_count })}</span>
        </div>
        <PagedGrid
          serverId={serverId}
          loadKey={`${serverId}/${libraryId}/collection/${open.id}`}
          fetchPage={fetchPage}
          emptyText={t("browse.emptyCollection")}
          showCount={false}
        />
      </div>
    );
  }

  if (error) return <Alert onRetry={retryLoads}>{errorMessage(t, error)}</Alert>;
  if (!data) return <GridSkeleton />;
  if (data.length === 0) return <p className="text-muted-foreground">{t("browse.noCollections")}</p>;
  return (
    <ul className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-x-4 gap-y-6">
      {data.map((c) => (
        <li key={c.id}>
          <CollectionTile
            serverId={serverId}
            card={c}
            onOpen={() => {
              // A step of its own: Back leads to the collections again.
              setParams({ tab: "collections", c: c.id });
            }}
          />
        </li>
      ))}
    </ul>
  );
}

export function CollectionTile({
  serverId,
  card,
  onOpen,
}: {
  serverId: string;
  card: CollectionCard;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const [failed, setFailed] = useState(false);
  const src = failed ? undefined : artwork(serverId, card.poster_url);
  return (
    <button type="button" onClick={onOpen} className="media-card group/c w-full text-left focus-visible:outline-none">
      <span className="relative block aspect-[2/3] overflow-visible">
        {/* Two offset sheets read as a stack: a collection, not a single title. */}
        <span className="absolute inset-x-3 -top-1.5 h-full rounded-xl bg-surface-raised/50" />
        <span className="absolute inset-x-1.5 -top-0.5 h-full rounded-xl bg-surface-raised/80" />
        <span className="media-card-image relative block size-full overflow-hidden rounded-xl bg-surface-raised ring-ring group-focus-visible/c:ring-2">
          {src ? (
            <img
              src={src}
              alt=""
              loading="lazy"
              className="size-full object-cover"
              onError={() => {
                setFailed(true);
              }}
            />
          ) : (
            <span className="flex size-full items-center justify-center text-muted-foreground">
              <Layers className="size-8" />
            </span>
          )}
        </span>
      </span>
      <span className="mt-2 block truncate px-0.5 text-sm font-semibold">{card.title}</span>
      <span className="block px-0.5 text-xs font-medium text-muted-foreground">
        {t("browse.count", { count: card.item_count })}
      </span>
    </button>
  );
}

/* ---------------------------------------------------------------- library tab controls */

function MenuButton({ label, value, open }: { label: string; value: string; open: boolean }) {
  return (
    <span className="flex h-9 items-center gap-2 rounded-full border border-border px-4 text-sm transition hover:border-foreground/40">
      <span className="text-muted-foreground">{label}</span>
      <span className="font-medium">{value}</span>
      <ChevronDown className={`size-3.5 text-muted-foreground transition ${open ? "rotate-180" : ""}`} />
    </span>
  );
}

function Option({ selected, onSelect, children }: { selected: boolean; onSelect: () => void; children: string }) {
  return (
    <button
      type="button"
      role="menuitemradio"
      aria-checked={selected}
      onClick={onSelect}
      className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-sm hover:bg-surface-hover focus-visible:bg-surface-hover focus-visible:outline-none"
    >
      <Check className={`size-4 ${selected ? "opacity-100" : "opacity-0"}`} />
      {children}
    </button>
  );
}

/**
 * A–Z rail in the web app's shape (silo-server/web/src/components/catalog/LetterBar.tsx@6791aac): a rounded panel
 * pinned to the window's right edge, the current letter in a filled circle. A letter filters the grid to titles
 * starting with it (`name_prefix`); the current letter clears it.
 */
function LetterRail({ value, onChange }: { value: string | null; onChange: (v: string | null) => void }) {
  const { t } = useTranslation();
  return (
    <nav
      aria-label={t("browse.jumpToLetter")}
      className="surface-panel fixed top-[calc(50%+2rem)] right-1.5 z-30 hidden h-[min(42rem,calc(100dvh-12rem))] -translate-y-1/2 flex-col items-stretch rounded-full py-1.5 select-none sm:right-2.5 md:flex"
    >
      {LETTERS.map((l) => (
        <button
          key={l}
          type="button"
          aria-pressed={value === l}
          onClick={() => {
            onChange(value === l ? null : l);
          }}
          className={`flex min-h-0 w-6 flex-1 items-center justify-center rounded-full text-[11px] leading-none font-semibold transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none ${
            value === l ? "bg-primary text-primary-foreground" : "text-muted-foreground hover:text-foreground"
          }`}
        >
          {l}
        </button>
      ))}
    </nav>
  );
}

/** Round "back to top" button, bottom right, once the page has scrolled a screen down. */
export function ScrollTop() {
  const { t } = useTranslation();
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const main = document.getElementById("main");
    if (!main) return;
    const onScroll = () => {
      setShown(main.scrollTop > main.clientHeight);
    };
    main.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      main.removeEventListener("scroll", onScroll);
    };
  }, []);
  return (
    <button
      type="button"
      aria-label={t("browse.scrollTop")}
      title={t("browse.scrollTop")}
      tabIndex={shown ? 0 : -1}
      onClick={() => {
        const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
        document.getElementById("main")?.scrollTo({ top: 0, behavior: reduce ? "auto" : "smooth" });
      }}
      className={`surface-panel fixed right-1.5 bottom-5 z-30 flex size-11 items-center justify-center rounded-full transition duration-200 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none sm:right-2.5 ${
        shown ? "opacity-100" : "pointer-events-none translate-y-2 opacity-0"
      }`}
    >
      <ArrowUp className="size-5" />
    </button>
  );
}

type WatchState = "all" | "unwatched" | "in_progress" | "watched";

interface Filters {
  genre: string | null;
  decade: number | null;
  contentRating: string | null;
  studio: string | null;
  network: string | null;
  language: string | null;
  country: string | null;
  watch: WatchState;
  fourK: boolean;
  hdr: boolean;
  dolbyVision: boolean;
  minRating: number | null;
  addedDays: number | null;
}

const NO_FILTERS: Filters = {
  genre: null,
  decade: null,
  contentRating: null,
  studio: null,
  network: null,
  language: null,
  country: null,
  watch: "all",
  fourK: false,
  hdr: false,
  dolbyVision: false,
  minRating: null,
  addedDays: null,
};

/** Rule shapes from the web app's guided filter editor (see `FilterRule`). */
function filterRules(f: Filters): FilterRule[] {
  const rules: FilterRule[] = [];
  const is = (field: string, value: string | boolean | null) => {
    if (value !== null && value !== false) rules.push({ field, op: "is", value });
  };
  is("content_rating", f.contentRating);
  is("studio", f.studio);
  is("network", f.network);
  is("original_language", f.language);
  is("country", f.country);
  if (f.watch === "watched") is("watched", true);
  if (f.watch === "in_progress") is("in_progress", true);
  if (f.watch === "unwatched") {
    rules.push({ field: "watched", op: "is", value: false }, { field: "in_progress", op: "is", value: false });
  }
  if (f.fourK) is("resolution", "2160p");
  is("hdr", f.hdr);
  is("dolby_vision", f.dolbyVision);
  if (f.minRating !== null) rules.push({ field: "rating_imdb", op: "gte", value: f.minRating });
  if (f.addedDays !== null) rules.push({ field: "added_at", op: "in_last", value: `${String(f.addedDays)}d` });
  return rules;
}

/** The filters kept in the page address (only those set). */
function readFilters(v: string | null): Filters {
  try {
    const set: unknown = JSON.parse(v ?? "{}");
    return typeof set === "object" ? { ...NO_FILTERS, ...set } : NO_FILTERS;
  } catch {
    return NO_FILTERS;
  }
}

function writeFilters(f: Filters): string | null {
  const set = Object.entries(f).filter(([k, v]) => v !== NO_FILTERS[k as keyof Filters]);
  return set.length > 0 ? JSON.stringify(Object.fromEntries(set)) : null;
}

function activeCount(f: Filters): number {
  return (Object.keys(NO_FILTERS) as (keyof Filters)[]).filter((k) => f[k] !== NO_FILTERS[k]).length;
}

function languageName(code: string, locale: string): string {
  try {
    return new Intl.DisplayNames([locale], { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}

function regionName(code: string, locale: string): string {
  if (!/^[A-Za-z]{2}$/.test(code)) return code;
  try {
    return new Intl.DisplayNames([locale], { type: "region" }).of(code.toUpperCase()) ?? code;
  } catch {
    return code;
  }
}

function LibraryTab({ serverId, libraryId }: { serverId: string; libraryId: string }) {
  const { t, i18n } = useTranslation();
  // In the page address, so Back from a title finds them again.
  const [params, setParams] = useSearchParams();
  const put = (key: string, v: string | null) => {
    setParams(
      (p) => {
        if (v === null) p.delete(key);
        else p.set(key, v);
        return p;
      },
      { replace: true },
    );
  };
  const sort = SORTS.find((s) => s === params.get("sort")) ?? "title";
  const setSort = (s: Sort) => {
    put("sort", s === "title" ? null : s);
  };
  const letter = params.get("letter");
  const setLetter = (l: string | null) => {
    put("letter", l);
  };
  const rawFilters = params.get("f");
  const f = useMemo(() => readFilters(rawFilters), [rawFilters]);
  const setF = (v: Filters) => {
    put("f", writeFilters(v));
  };
  const [shuffleSeed, setShuffleSeed] = useState(0);
  const { data: facets } = useLoad(`${serverId}/${libraryId}/filters`, () => catalog.filters(serverId, libraryId));
  const query = useMemo<CatalogQuery>(() => {
    const rules = filterRules(f);
    return {
      libraryId,
      sort,
      ...(letter ? { namePrefix: letter } : {}),
      ...(f.genre ? { genre: f.genre } : {}),
      ...(f.decade ? { yearMin: f.decade, yearMax: f.decade + 9 } : {}),
      ...(rules.length > 0 ? { rules } : {}),
    };
  }, [libraryId, sort, letter, f]);
  const count = activeCount(f);
  const sortLabel = (s: Sort) => t(`browse.sorts.${s.replace("-", "")}`);
  const set =
    <K extends keyof Filters>(key: K) =>
    (v: Filters[K]) => {
      setF({ ...f, [key]: v });
    };
  const str = (key: "contentRating" | "studio" | "network" | "language" | "country") => ({
    value: f[key],
    onChange: set(key),
  });

  return (
    <div className="flex flex-col gap-5 md:pr-10">
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={() => {
            setSort("random");
            setShuffleSeed((x) => x + 1);
          }}
          className="flex h-9 items-center gap-2 rounded-full bg-foreground px-4 text-sm font-semibold text-background transition hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        >
          <Shuffle className="size-4" />
          {t("browse.shuffle")}
        </button>
        <Popover
          label={t("browse.sort")}
          trigger={(open) => <MenuButton label={t("browse.sort")} value={sortLabel(sort)} open={open} />}
        >
          {(close) =>
            SORTS.map((s) => (
              <Option
                key={s}
                selected={s === sort}
                onSelect={() => {
                  setSort(s);
                  close();
                }}
              >
                {sortLabel(s)}
              </Option>
            ))
          }
        </Popover>
        <Popover
          label={t("browse.filters")}
          trigger={() => (
            <span
              className={`flex h-9 items-center gap-2 rounded-full border px-4 text-sm transition hover:border-foreground/40 ${
                count > 0 ? "border-foreground text-foreground" : "border-border"
              }`}
            >
              <SlidersHorizontal className="size-4" />
              {t("browse.filters")}
              {count > 0 ? (
                <span className="flex size-5 items-center justify-center rounded-full bg-foreground text-[10px] font-bold text-background">
                  {count}
                </span>
              ) : null}
            </span>
          )}
        >
          {() => (
            <div className="flex max-h-[min(36rem,calc(100dvh-12rem))] w-[min(34rem,calc(100vw-6rem))] flex-col gap-5 overflow-y-auto p-4">
              <FilterChips
                title={t("browse.watchState")}
                values={["all", "unwatched", "in_progress", "watched"]}
                format={(v) =>
                  t(
                    `browse.watch${v === "in_progress" ? "InProgress" : v.charAt(0).toUpperCase() + v.slice(1)}` as "browse.watchAll",
                  )
                }
                value={f.watch}
                onChange={(v) => {
                  set("watch")((v ?? "all") as WatchState);
                }}
              />
              <ToggleChips
                title={t("browse.quality")}
                items={[
                  {
                    label: "4K",
                    on: f.fourK,
                    toggle: () => {
                      set("fourK")(!f.fourK);
                    },
                  },
                  {
                    label: "HDR",
                    on: f.hdr,
                    toggle: () => {
                      set("hdr")(!f.hdr);
                    },
                  },
                  {
                    label: "Dolby Vision",
                    on: f.dolbyVision,
                    toggle: () => {
                      set("dolbyVision")(!f.dolbyVision);
                    },
                  },
                ]}
              />
              <FilterChips
                title={t("browse.genre")}
                values={facets?.genres ?? []}
                value={f.genre}
                onChange={set("genre")}
              />
              <FilterChips
                title={t("browse.decade")}
                values={DECADES.map(String)}
                format={(d) => `${d}s`}
                value={f.decade === null ? null : String(f.decade)}
                onChange={(d) => {
                  set("decade")(d === null ? null : Number(d));
                }}
              />
              <FilterChips
                title={t("browse.minRating")}
                values={["6", "7", "8"]}
                format={(n) => t("browse.minRatingN", { n })}
                value={f.minRating === null ? null : String(f.minRating)}
                onChange={(n) => {
                  set("minRating")(n === null ? null : Number(n));
                }}
              />
              <FilterChips
                title={t("browse.added")}
                values={["7", "30", "90"]}
                format={(n) => t("browse.addedWithin", { n })}
                value={f.addedDays === null ? null : String(f.addedDays)}
                onChange={(n) => {
                  set("addedDays")(n === null ? null : Number(n));
                }}
              />
              <FilterChips
                title={t("browse.contentRating")}
                values={facets?.content_ratings ?? []}
                {...str("contentRating")}
              />
              <FilterChips
                title={t("browse.language")}
                values={facets?.original_languages ?? []}
                format={(c) => languageName(c, i18n.language)}
                {...str("language")}
              />
              <FilterChips title={t("browse.studio")} values={facets?.studios ?? []} {...str("studio")} />
              <FilterChips title={t("browse.network")} values={facets?.networks ?? []} {...str("network")} />
              <FilterChips
                title={t("browse.country")}
                values={facets?.countries ?? []}
                format={(c) => regionName(c, i18n.language)}
                {...str("country")}
              />
              {count > 0 ? (
                <button
                  type="button"
                  onClick={() => {
                    setF(NO_FILTERS);
                  }}
                  className="self-start text-sm font-medium text-muted-foreground hover:text-foreground"
                >
                  {t("browse.clearFilters")}
                </button>
              ) : null}
            </div>
          )}
        </Popover>
        {letter ? (
          <button
            type="button"
            onClick={() => {
              setLetter(null);
            }}
            className="flex h-9 items-center gap-1.5 rounded-full border border-foreground px-3 text-sm font-medium"
          >
            {t("browse.startsWith", { letter })} ×
          </button>
        ) : null}
      </div>
      <ItemGrid
        serverId={serverId}
        query={query}
        nonce={sort === "random" ? shuffleSeed : 0}
        emptyText={t("browse.emptyLibrary")}
      />
      <LetterRail value={letter} onChange={setLetter} />
      <ScrollTop />
    </div>
  );
}

const chip = (on: boolean) =>
  `rounded-full border px-3 py-1 text-xs font-medium transition focus-visible:outline-2 focus-visible:outline-ring ${
    on
      ? "border-foreground bg-foreground text-background"
      : "border-border text-muted-foreground hover:text-foreground hover:border-foreground/40"
  }`;

/** Facets with more values than this get a search field and show only the best matches. */
const SEARCH_AT = 16;
/** Matches shown at once in a searchable facet (the selected value is always among them). */
const SHOW = 14;

export function FilterChips({
  title,
  values,
  value,
  onChange,
  format = (v) => v,
}: {
  title: string;
  values: string[];
  value: string | null;
  onChange: (v: string | null) => void;
  format?: (v: string) => string;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  if (values.length === 0) return null;
  const searchable = values.length > SEARCH_AT;
  const q = query.trim().toLocaleLowerCase();
  let shown = values;
  let more = 0;
  if (searchable) {
    const hits = q
      ? values
          .map((v) => ({ v, at: format(v).toLocaleLowerCase().indexOf(q) }))
          .filter((x) => x.at >= 0)
          // Prefix matches first, then the rest in the server's order.
          .sort((x, y) => Number(x.at !== 0) - Number(y.at !== 0))
          .map((x) => x.v)
      : values;
    const head = hits.filter((v) => v !== value).slice(0, value === null ? SHOW : SHOW - 1);
    shown = value !== null ? [value, ...head] : head;
    more = Math.max(0, hits.length - head.length - (value !== null && hits.includes(value) ? 1 : 0));
  }
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-3">
        <span className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">{title}</span>
        {searchable ? (
          <label className="flex h-7 w-44 items-center gap-1.5 rounded-full border border-border px-2.5 text-xs focus-within:border-foreground/50">
            <Search className="size-3.5 shrink-0 text-muted-foreground" />
            <input
              type="search"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
              }}
              placeholder={t("browse.searchFacet", { title })}
              aria-label={t("browse.searchFacet", { title })}
              className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-muted-foreground/70"
            />
          </label>
        ) : null}
      </div>
      <div className="flex flex-wrap gap-1.5">
        {shown.map((v) => (
          <button
            key={v}
            type="button"
            aria-pressed={value === v}
            onClick={() => {
              onChange(value === v ? null : v);
            }}
            className={chip(value === v)}
          >
            {format(v)}
          </button>
        ))}
        {searchable && shown.length === 0 ? (
          <span className="py-1 text-xs text-muted-foreground">{t("browse.noFacetMatch")}</span>
        ) : null}
      </div>
      {more > 0 ? (
        <span className="text-[11px] text-muted-foreground">{t("browse.moreFacets", { count: more })}</span>
      ) : null}
    </div>
  );
}

function ToggleChips({ title, items }: { title: string; items: { label: string; on: boolean; toggle: () => void }[] }) {
  return (
    <div className="flex flex-col gap-2">
      <span className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">{title}</span>
      <div className="flex flex-wrap gap-1.5">
        {items.map((x) => (
          <button key={x.label} type="button" aria-pressed={x.on} onClick={x.toggle} className={chip(x.on)}>
            {x.label}
          </button>
        ))}
      </div>
    </div>
  );
}

/* ---------------------------------------------------------------- page */

const TABS = ["recommended", "library", "collections"] as const;
type Tab = (typeof TABS)[number];

export function Library() {
  const { t } = useTranslation();
  const { serverId = "", libraryId = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const tab: Tab = TABS.find((x) => x === params.get("tab")) ?? "library";
  const { data: libraries } = useLoad(`${serverId}/libraries`, () => silo.librariesList(serverId));
  const name = libraries?.find((l) => l.id === libraryId)?.name;

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <h1 className="text-3xl font-semibold tracking-tight">{name || t("libraries.title")}</h1>
        <div role="tablist" aria-label={t("browse.views")} className="flex gap-1 rounded-full border border-border p-1">
          {TABS.map((x) => (
            <button
              key={x}
              type="button"
              role="tab"
              aria-selected={tab === x}
              onClick={() => {
                setParams(
                  (p) => {
                    if (x === "library") p.delete("tab");
                    else p.set("tab", x);
                    p.delete("c");
                    return p;
                  },
                  { replace: true },
                );
              }}
              className={`rounded-full px-4 py-1.5 text-sm font-medium transition focus-visible:outline-2 focus-visible:outline-ring ${
                tab === x ? "bg-foreground text-background" : "text-muted-foreground hover:text-foreground"
              }`}
            >
              {t(`browse.tabs.${x}`)}
            </button>
          ))}
        </div>
      </div>
      {tab === "recommended" ? <Recommended key={libraryId} serverId={serverId} libraryId={libraryId} /> : null}
      {tab === "library" ? <LibraryTab key={libraryId} serverId={serverId} libraryId={libraryId} /> : null}
      {tab === "collections" ? <Collections key={libraryId} serverId={serverId} libraryId={libraryId} /> : null}
    </div>
  );
}
