import { act, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import "../i18n";
import { catalog } from "../lib/catalog";
import { retryLoads } from "../lib/events";
import { silo } from "../lib/silo";
import { PlayerProvider } from "../player/PlayerProvider";
import { Shell } from "./Shell";

afterEach(() => {
  vi.restoreAllMocks();
});

it("loads the libraries once the server is back after a start without it", async () => {
  vi.spyOn(catalog, "notificationsUnread").mockResolvedValue(0);
  const list = vi
    .spyOn(silo, "librariesList")
    .mockRejectedValueOnce({ code: "unreachable", message: "down" })
    .mockResolvedValue([{ id: 1, name: "Movies", type: "movies" }] as never);
  render(
    <MemoryRouter initialEntries={["/servers/srv/home"]}>
      <PlayerProvider>
        <Routes>
          <Route path="/servers/:serverId" element={<Shell />}>
            <Route path="home" element={<p>page</p>} />
          </Route>
        </Routes>
      </PlayerProvider>
    </MemoryRouter>,
  );
  await waitFor(() => {
    expect(list).toHaveBeenCalledTimes(1);
  });
  expect(screen.queryByRole("link", { name: "Movies" })).toBeNull();
  act(retryLoads);
  expect(await screen.findByRole("link", { name: "Movies" })).toBeTruthy();
});
