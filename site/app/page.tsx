import Link from "next/link";
import { Controller } from "@/components/controller";
import { Band, MotionSwitch } from "@/components/one-line";
import { openCharts } from "@/lib/perf";
import { asset, releases, repo } from "@/lib/site";
import "./landing.css";

const buttons = [
  ["a", "A", "Select or play"],
  ["b", "B", "Back"],
  ["x", "X", "Search, or pause"],
  ["y", "Y", "Poster menu, or subtitles"],
  ["bumper", "LB RB", "Back or forward a minute"],
  ["trigger", "LT RT", "Previous or next chapter"],
  ["view", "View", "TV mode on or off"],
];

const more = [
  [
    "Watch Together",
    "Share a room code. Play, pause and seek stay in sync for everyone in the room.",
    "watch-together",
  ],
  [
    "Audio and receivers",
    "Choose the output and speaker layout, or send TrueHD and DTS-HD unchanged to a receiver that can decode them.",
    "audio",
  ],
  [
    "Your own mpv.conf",
    "nuaro picks picture and sound settings for your PC and each film. Your own file takes over any option you want.",
    "playback/#advanced-your-own-mpv-options",
  ],
  [
    "Subtitles",
    "Search long track lists, change size and colour, or let your server find and translate them.",
    "playback/#subtitles",
  ],
  [
    "Audiobooks and manga",
    "Chapters, speed and a sleep timer for listening. EPUB, PDF and CBZ for reading, also from right to left.",
    "audiobooks-and-reading",
  ],
  [
    "Themes",
    "Eleven of them, including True Black for OLED screens.",
    "themes",
  ],
];

function DownloadLink() {
  return (
    <div className="cta">
      <a className="pill" href={releases + "/latest"}>
        Download for Windows
      </a>
    </div>
  );
}

function Screen({
  name,
  height,
  alt,
}: {
  name: string;
  height: number;
  alt: string;
}) {
  return (
    <div className="screen">
      <img
        src={asset(`/screens/${name}.webp`)}
        width={2880}
        height={height}
        alt={alt}
        loading="lazy"
      />
    </div>
  );
}

export default function Home() {
  return (
    <div className="landing">
      <header className="top">
        <span className="name">
          <img src={asset("/icon.svg")} width={26} height={26} alt="" />
          nuaro
        </span>
        <nav aria-label="Main">
          <Link href="/docs">Docs</Link>
          <a href={repo}>GitHub</a>
        </nav>
        <MotionSwitch />
      </header>
      <main>
        <section className="hero">
          <Band />
          <div className="mark">
            <svg viewBox="0 0 400 400" aria-hidden="true">
              <path
                className="line"
                pathLength="1"
                d="M50 350V50H200A150 150 0 0 1 350 200V350"
              />
              <path
                className="dot"
                pathLength="1"
                d="M50 350V50H200A150 150 0 0 1 350 200V350"
              />
            </svg>
          </div>
          <h1>A Windows player for your Silo library</h1>
          <DownloadLink />
          <p className="note">
            4K HDR at your desk or on the TV, with a mouse, a keyboard or an
            Xbox controller. Free and open source, no telemetry.
          </p>
        </section>

        <section className="tv">
          <Band />
          <Screen
            name="tv"
            height={1620}
            alt="TV mode with large posters and one selected by the controller"
          />
          <div className="text">
            <h2>TV mode for the sofa</h2>
            <p>
              The app fills the screen, and text and controls get larger. Press
              View on the controller to switch it on.
            </p>
          </div>
        </section>

        <section className="pad">
          <Band />
          <div className="text">
            <h2>Browse and play with an Xbox controller</h2>
            <p>
              Press A on a text field and a keyboard opens on screen. A remote
              that sends arrow keys works as well.
            </p>
            <dl>
              {buttons.map(([id, key, does]) => (
                <div key={id} data-row={id}>
                  <dt>{key}</dt>
                  <dd>{does}</dd>
                </div>
              ))}
            </dl>
            <Link href="/docs/tv-and-controller">TV and controller guide</Link>
          </div>
          <div className="controller">
            <Controller />
          </div>
        </section>

        <section className="speed spine">
          <Band />
          <div className="text">
            <h2>Ready in 0.4 seconds</h2>
            <p>
              nuaro is one native program with no browser inside. The download
              is 48 MB.
            </p>
          </div>
          <dl>
            {openCharts.map(({ title, unit, rows }) => {
              const top = Math.max(...rows.map(([, value]) => value));
              return (
                <div key={title}>
                  <dt>{title}</dt>
                  {rows.map(([name, value]) => (
                    <dd
                      key={name}
                      style={{ "--v": value / top } as React.CSSProperties}
                    >
                      <i />
                      <b>
                        {value} {unit}
                      </b>
                      {name}
                    </dd>
                  ))}
                </div>
              );
            })}
          </dl>
          <small>
            Median of several runs on an Intel Core Ultra 7 laptop with 32 GB of
            memory, 30 December 2026. nuaro showed its built-in demo library, so
            a real server adds its own response time. Emby Theater showed a
            larger, real library. During a film nuaro needs more memory because
            it loads far ahead.{" "}
            <Link href="/docs/performance">How it was measured</Link>
          </small>
        </section>

        <section className="film">
          <Band />
          <Screen
            name="player"
            height={1620}
            alt="The player over a moonlit sky, with Direct Play, chapter marks and the remaining time"
          />
          <div className="text">
            <h2>HDR that fits your monitor</h2>
            <div>
              <p>
                nuaro adapts HDR films to the peak brightness of the screen you
                watch on. It can switch Windows HDR and the refresh rate for a
                film, and puts both back afterwards.
              </p>
              <Link href="/docs/hdr-and-displays">HDR and displays</Link>
            </div>
          </div>
        </section>

        <section className="seek">
          <div className="stage">
            <Band track />
            <div className="thumb" aria-hidden="true">
              {[0, 1, 2, 3].map((i) => (
                <i
                  key={i}
                  style={{ backgroundImage: `url(${asset("/screens/film.webp")})` }}
                />
              ))}
              <b />
            </div>
            <div className="text">
              <h2>See the scene before you jump</h2>
              <div>
                <p>
                  Hover over the timeline for a picture. If your server has
                  none, nuaro makes them from the film while it plays directly,
                  or gets them from Seekr.tv with your own API key.
                </p>
                <Link href="/docs/playback/#seek-previews">
                  Timeline previews
                </Link>
              </div>
            </div>
          </div>
        </section>

        <section className="lib">
          <Band />
          <Screen
            name="home"
            height={1800}
            alt="Home with a featured film above a row of films with watch progress"
          />
          <div className="text">
            <h2>Everything on your server</h2>
            <p>
              Films, series, audiobooks and books. Arrange the rows on Home,
              filter a library or jump to a letter.
            </p>
            <Link href="/docs/browsing">Browsing</Link>
          </div>
        </section>

        <section className="more spine">
          <Band />
          <ul>
            {more.map(([label, copy, path]) => (
              <li key={path}>
                <Link href={"/docs/" + path}>
                  {label}
                  <span>{copy}</span>
                </Link>
              </li>
            ))}
          </ul>
        </section>

        <section className="end spine">
          <Band />
          <DownloadLink />
          <div className="text">
            <p>
              For Windows 11 x64 with a GPU that decodes video through Direct3D
              11. You also need an account on a Silo server. The installer is
              unsigned, so Windows warns about it. Compare its SHA-256 with the
              one on the release page.
            </p>
            <p>
              nuaro used to be called Granary. Version 3.12 still has the old
              name and icon.
            </p>
            <Link href="/docs/installation">Setup guide</Link>
          </div>
        </section>
      </main>
      <footer>
        <a href={releases}>Releases</a>
        <Link href="/docs/troubleshooting">Support</Link>
        <a href={repo + "/issues"}>Issues</a>
        <a href={repo + "/blob/main/LICENSE"}>AGPL-3.0</a>
        <p>
          Compatible with Silo. nuaro is an independent project. Silo is a
          trademark of Silo Media L.L.C., which does not sponsor or endorse
          nuaro. The films shown are made up.
        </p>
      </footer>
    </div>
  );
}
