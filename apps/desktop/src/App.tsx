import { useEffect, type ReactNode } from "react";
import { HashRouter, Navigate, Route, Routes, useNavigate } from "react-router";
import { goSignIn } from "./lib/nav";
import { onRevoked } from "./lib/silo";
import { About } from "./routes/About";
import { OfflineBanner } from "./components/OfflineBanner";
import { BackButton } from "./components/ui";
import { AddServer } from "./routes/AddServer";
import { Home } from "./routes/Home";
import { Shell } from "./components/Shell";
import { applySettings, loadSettings } from "./lib/settings";
import { Item } from "./routes/Item";
import { Person } from "./routes/Person";
import { Calendar } from "./routes/Calendar";
import { BoxSetPage, CollectionPage, Collections } from "./routes/Collections";
import { Notifications } from "./routes/Notifications";
import { PersonalList } from "./routes/PersonalList";
import { RecommendationSection, Recommendations } from "./routes/Recommendations";
import { Requests } from "./routes/Requests";
import { Library } from "./routes/Library";
import { Search } from "./routes/Search";
import { ServerHome } from "./routes/ServerHome";
import { Settings } from "./routes/Settings";
import { Login } from "./routes/Login";
import { Profiles } from "./routes/Profiles";
import { usePlayer } from "./player/context";
import { PlayerProvider } from "./player/PlayerProvider";
import { PlayerView } from "./player/PlayerView";
import { TogetherProvider } from "./player/TogetherProvider";
import { WatchParty } from "./routes/WatchParty";
import { Reader } from "./reader/Reader";

/** The host emits `auth://revoked` when the server rejects a stored session: go back to sign-in for that server. */
function RevokedListener() {
  const navigate = useNavigate();
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    void onRevoked((serverId) => {
      goSignIn(navigate, serverId);
    }).then((u) => {
      if (alive) unlisten = u;
      else u();
    });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [navigate]);
  return null;
}

/** The library stays mounted (scroll, state) but hidden while the player view is up. */
function HiddenWhilePlaying({ children }: { children: ReactNode }) {
  const { state } = usePlayer();
  return <div className={state.active ? "hidden" : "contents"}>{children}</div>;
}

export function AppRoutes() {
  return (
    <PlayerProvider>
      <TogetherProvider>
        <RevokedListener />
        <OfflineBanner />
        <PlayerView />
        <HiddenWhilePlaying>
          <Routes>
            <Route path="/servers/add" element={<AddServer />} />
            <Route path="/servers/:serverId/login" element={<Login />} />
            <Route path="/servers/:serverId/profiles" element={<Profiles />} />
            <Route path="/servers/:serverId/read/:contentId" element={<Reader />} />
            <Route path="/servers/:serverId" element={<Shell />}>
              <Route path="home" element={<ServerHome />} />
              <Route path="library/:libraryId" element={<Library />} />
              <Route path="search" element={<Search />} />
              <Route path="item/:itemId" element={<Item />} />
              <Route path="person/:personId" element={<Person />} />
              <Route path="list/:source" element={<PersonalList />} />
              <Route path="calendar" element={<Calendar />} />
              <Route path="watch-party" element={<WatchParty />} />
              <Route path="requests" element={<Requests />} />
              <Route path="notifications" element={<Notifications />} />
              <Route path="recommendations" element={<Recommendations />} />
              <Route path="recommendations/:kind" element={<RecommendationSection />} />
              <Route path="recommendations/:kind/:key" element={<RecommendationSection />} />
              <Route path="collections" element={<Collections />} />
              <Route path="collection/user/:collectionId" element={<CollectionPage />} />
              <Route path="collection/library/:libraryId/:collectionId" element={<CollectionPage />} />
              <Route path="box-set/:libraryId/:boxSetId" element={<BoxSetPage />} />
              <Route path="settings" element={<Settings />} />
              <Route path="about" element={<About />} />
              <Route index element={<Navigate to="home" replace />} />
              <Route path="libraries" element={<Navigate to="../home" replace />} />
            </Route>
            <Route
              path="/settings"
              element={
                <ServerlessPage>
                  <Settings />
                </ServerlessPage>
              }
            />
            <Route
              path="/about"
              element={
                <ServerlessPage>
                  <About />
                </ServerlessPage>
              }
            />
            <Route path="*" element={<Home />} />
          </Routes>
        </HiddenWhilePlaying>
      </TogetherProvider>
    </PlayerProvider>
  );
}

/** Settings or About opened before a server is chosen: a Back pill returns to the server list, as on other pages. */
function ServerlessPage({ children }: { children: ReactNode }) {
  return (
    <main className="mx-auto flex w-full max-w-3xl flex-col gap-4 p-6">
      <BackButton fallback="/" />
      {children}
    </main>
  );
}

/** Theme and language from the saved settings, once at startup (the Settings screen re-applies on change). */
function ApplySettings() {
  useEffect(() => {
    void loadSettings()
      .then(applySettings)
      .catch(() => undefined);
  }, []);
  return null;
}

export function App() {
  return (
    <HashRouter>
      <ApplySettings />
      <AppRoutes />
    </HashRouter>
  );
}
