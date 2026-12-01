import { act, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import "../i18n";
import { catalog, type CatalogItem } from "../lib/catalog";
import { silo } from "../lib/silo";
import { PlayerProvider } from "../player/PlayerProvider";
import { PlayerView } from "../player/PlayerView";
import { Library, PagedGrid } from "./Library";

const item = (id: string) => ({ content_id: id, type: "movie", title: id }) as unknown as CatalogItem;
const page = (ids: string[], next: string | null = null) => ({
  items: ids.map(item),
  page: next ? { has_more: true, next_cursor: next } : { has_more: false, next_cursor: null },
  total: 9,
});
const titles = () =>
  screen
    .queryAllByRole("link", { name: /^[a-z]\d$/ })
    .map((l) => l.textContent)
    .filter(Boolean);
const flush = () => act(() => new Promise((r) => setTimeout(r, 0)));

afterEach(() => {
  vi.restoreAllMocks();
});

describe("PagedGrid", () => {
  type Fetch = (cursor: string | null) => Promise<ReturnType<typeof page>>;
  const grid = (loadKey: string, fetchPage: Fetch, refresh = 0) => (
    <MemoryRouter>
      <PlayerProvider>
        <PagedGrid serverId="srv" loadKey={loadKey} fetchPage={fetchPage} emptyText="" refresh={refresh} />
      </PlayerProvider>
    </MemoryRouter>
  );

  it("refreshes all the pages shown, in place", async () => {
    let shift = 0;
    const fetch: Fetch = (c) =>
      Promise.resolve(c === null ? page([`a${String(1 + shift)}`, "b2"], "2") : page(["c3", "d4"]));
    const { rerender } = render(grid("k", fetch));
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await flush();
    expect(new Set(titles())).toEqual(new Set(["a1", "b2", "c3", "d4"]));
    shift = 1;
    rerender(grid("k", fetch, 1));
    // Still there while it reloads.
    expect(titles()).toContain("a1");
    await flush();
    expect(new Set(titles())).toEqual(new Set(["a2", "b2", "c3", "d4"]));
  });

  it("forgets a failed page when the list changes", async () => {
    const bad: Fetch = (c) => (c === null ? Promise.resolve(page(["a1"], "2")) : Promise.reject(new Error("net")));
    const { rerender } = render(grid("one", bad));
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await flush();
    expect(screen.getByRole("alert")).toBeTruthy();
    const good: Fetch = (c) => Promise.resolve(c === null ? page(["b1"], "2") : page(["b2"]));
    rerender(grid("two", good));
    await flush();
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await flush();
    expect(titles()).toContain("b2");
  });
});

it("finds its sort, letter and filters in the address, and says when Play fails", async () => {
  const browse = vi.spyOn(catalog, "browse").mockResolvedValue(page(["a1"]) as never);
  vi.spyOn(catalog, "filters").mockResolvedValue({ genres: [] } as never);
  vi.spyOn(silo, "librariesList").mockResolvedValue([]);
  vi.spyOn(catalog, "watch").mockRejectedValue({ code: "unreachable", message: "down" });
  vi.spyOn(catalog, "item").mockRejectedValue(new Error("no artwork"));
  const f = encodeURIComponent(JSON.stringify({ decade: 1990 }));
  render(
    <MemoryRouter initialEntries={[`/servers/srv/library/l1?sort=-year&letter=B&f=${f}`]}>
      <PlayerProvider>
        <PlayerView />
        <Routes>
          <Route path="/servers/:serverId/library/:libraryId" element={<Library />} />
        </Routes>
      </PlayerProvider>
    </MemoryRouter>,
  );
  await flush();
  const query = () => browse.mock.lastCall?.[1];
  expect(query()).toMatchObject({ sort: "-year", namePrefix: "B", yearMin: 1990, yearMax: 1999 });
  fireEvent.click(screen.getByRole("button", { name: "Sort by" }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Title" }));
  await flush();
  expect(query()).toMatchObject({ sort: "title", namePrefix: "B", yearMin: 1990 });
  const card = screen.getAllByRole("link", { name: "a1" })[0];
  if (card) fireEvent.contextMenu(card);
  fireEvent.click(screen.getByRole("menuitem", { name: "Play" }));
  await flush();
  expect(screen.getByText(/could not be reached/)).toBeTruthy();
});
