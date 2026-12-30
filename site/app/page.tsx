import Link from "next/link";
import { ArrowRight, ArrowUpRight, Download } from "lucide-react";
import { GithubIcon } from "@/components/github-icon";
import { Tour } from "@/components/tour";
import { Scene } from "@/components/scene";
import { Bars } from "@/components/bars";
import { openCharts } from "@/lib/perf";
import { asset, releases, repo } from "@/lib/site";

const highlights = [
  [
    "HDR that fits your monitor",
    "Granary adapts HDR films to the peak brightness of the monitor you are watching on. It can switch Windows HDR and the refresh rate for a film. Both go back to how they were afterwards. If the app crashes, it repairs them at the next start.",
    "hdr-and-displays",
  ],
  [
    "Previews on the timeline",
    "Hover over the timeline to see a scene before you jump to it. If your server has no pictures, Granary makes them from the film during Direct Play, or gets them from Seekr.tv with your own API key.",
    "playback/#seek-previews",
  ],
  [
    "Playback that survives a bad connection",
    "If your server stops answering, Granary keeps trying for up to five minutes and then continues where the film stopped. If a film keeps buffering, it can ask the server for a lower quality.",
    "streaming-quality",
  ],
  [
    "Good defaults, or your own mpv.conf",
    "Granary picks picture and sound settings for your PC and each film. If you know mpv, your own file takes over any picture, sound or buffering option, and the rest stays automatic.",
    "playback/#advanced-your-own-mpv-options",
  ],
];

const buttons = [
  ["A", "Select or play"],
  ["B", "Back"],
  ["X", "Search or pause"],
  ["Y", "Poster menu or subtitles"],
  ["LB RB", "Back or forward a minute"],
  ["LT RT", "Previous or next chapter"],
];

const guides = [
  [
    "Home and libraries",
    "Arrange the rows on Home, filter a library or jump to a letter. Right-click a poster to play it or mark it watched.",
    "browsing",
  ],
  [
    "Audio and receivers",
    "Choose an output and speaker layout, or send TrueHD and DTS-HD unchanged to a receiver that can decode them.",
    "audio",
  ],
  [
    "Subtitles",
    "Search long track lists, change size and colour, or let your server find and translate subtitles.",
    "playback/#subtitles",
  ],
  [
    "Watch Together",
    "Start a room and share its code. Play, pause and seek stay in sync for everyone in it.",
    "watch-together",
  ],
  [
    "Books and manga",
    "Listen to audiobooks with chapters and a sleep timer. Read EPUB, PDF and CBZ files, manga from right to left.",
    "audiobooks-and-reading",
  ],
  [
    "Streaming quality",
    "See whether a film plays directly or is converted, and why. Set a bitrate limit for a slower connection.",
    "streaming-quality",
  ],
  [
    "Keyboard shortcuts",
    "The keys are close to mpv's and follow your keyboard layout. Press F1 during playback for the full list.",
    "shortcuts",
  ],
  [
    "Themes and settings",
    "Pick one of 11 themes, including True Black for OLED screens. The app is in English and German.",
    "themes",
  ],
  [
    "Privacy",
    "Granary has no telemetry and needs no extra account. The FAQ lists the services it contacts and why.",
    "faq/#does-it-phone-home",
  ],
];

function DownloadLink() {
  return (
    <a className="download" href={releases + "/latest"}>
      <Download size={19} />
      Download for Windows
    </a>
  );
}

export default function Home() {
  return (
    <div className="landing" id="top">
      <header className="wrap">
        <a className="brand" href="#top">
          <img src={asset("/icon.svg")} width={38} height={38} alt="" />
          Granary
        </a>
        <nav aria-label="Main">
          <a href="#tour">Tour</a>
          <a href="#features">Features</a>
          <a href="#performance">Performance</a>
          <Link href="/docs">Docs</Link>
          <a href={repo} aria-label="Granary on GitHub">
            <GithubIcon className="size-5" />
          </a>
        </nav>
      </header>
      <main>
        <div className="hero">
          <div className="wrap intro">
            <h1>Granary</h1>
            <p>
              A native Windows player for your Silo library.
              <br />
              Watch films in 4K HDR at your desk or on the TV, with a mouse, a
              keyboard or an Xbox controller.
            </p>
            <div className="actions">
              <DownloadLink />
              <Link href="/docs/installation">
                Setup guide <ArrowRight size={17} />
              </Link>
            </div>
            <small>
              Windows 11 x64 · Free and open source · Requires a Silo server
            </small>
          </div>
          <Scene />
        </div>
        <Tour />
        <section className="wrap capabilities" id="features">
          <h2>What it does best</h2>
          <div className="guides highlights">
            {highlights.map(([label, copy, path]) => (
              <Link key={path} href={"/docs/" + path}>
                <h3>
                  {label}
                  <ArrowUpRight size={22} />
                </h3>
                <p>{copy}</p>
              </Link>
            ))}
          </div>
        </section>
        <section className="wrap sofa" id="controller">
          <div>
            <h2>Made for the TV, too</h2>
            <p>
              Browse, search your library and control a film with an Xbox-style
              controller. TV mode fills the screen and makes text and controls
              larger. A remote that sends arrow keys works as well.
            </p>
            <dl>
              {buttons.map(([key, does]) => (
                <div key={key}>
                  <dt>{key}</dt>
                  <dd>{does}</dd>
                </div>
              ))}
            </dl>
            <Link className="more" href="/docs/tv-and-controller">
              TV and controller guide <ArrowRight size={17} />
            </Link>
          </div>
          <img
            src={asset("/screens/tv.webp")}
            width={1440}
            height={810}
            alt="TV mode with large posters and one selected by the controller"
            loading="lazy"
          />
        </section>
        <section className="wrap speed" id="performance">
          <h2>Quick to open, easy on the processor</h2>
          <p>
            Granary is a single native program with no browser inside. On the
            test laptop it was ready 0.4 seconds after launch. With the Home
            page open it used 409 MB of memory and 0.2% of the processor.
          </p>
          <div className="charts">
            {openCharts.map((chart) => (
              <Bars key={chart.title} {...chart} />
            ))}
          </div>
          <p className="note">
            Median of several runs on an Intel Core Ultra 7 laptop with 32 GB of
            memory, 30 December 2026. Granary showed its built-in demo library,
            so a real server adds its own response time. Emby Theater showed a
            larger, real library. During a film Granary needs more memory
            because it loads far ahead.{" "}
            <Link href="/docs/performance">How it was measured</Link>
          </p>
        </section>
        <section className="wrap capabilities rest">
          <h2>Also inside</h2>
          <p>
            Granary connects to your own{" "}
            <a href="https://github.com/Silo-Server/silo-server">Silo server</a>
            . The interface is written in Rust and Slint, and video plays
            through libmpv.
          </p>
          <div className="guides">
            {guides.map(([label, copy, path]) => (
              <Link key={path} href={"/docs/" + path}>
                <h3>
                  {label}
                  <ArrowUpRight size={20} />
                </h3>
                <p>{copy}</p>
              </Link>
            ))}
          </div>
        </section>
        <section className="wrap start" id="download">
          <h2>Get started</h2>
          <div>
            <p>
              Use Windows 11 x64 with a GPU that supports Direct3D 11 video
              decoding. Download the setup EXE and compare its SHA-256 with the
              release checksum. The installer is unsigned, so Windows warns
              about it, and Smart App Control may block it. You also need an
              account on a Silo server.
            </p>
            <p>
              Enter your server address, sign in and choose a profile. Granary
              stores your session in Windows Credential Manager. Switch between
              Stable and Beta updates in Settings.
            </p>
            <div className="actions">
              <DownloadLink />
              <Link href="/docs/connecting">
                Connect to Silo <ArrowRight size={17} />
              </Link>
            </div>
          </div>
        </section>
      </main>
      <footer className="wrap">
        <div>
          <strong>Granary</strong>
          <a href={releases}>Releases</a>
          <Link href="/docs/troubleshooting">Support</Link>
          <a href={repo + "/issues"}>Issues</a>
          <a href={repo + "/blob/main/LICENSE"}>AGPL-3.0+</a>
        </div>
        <p>
          Original illustrations and fictional titles shown in native app
          previews. Media is supplied by your server.
        </p>
        <p>
          Granary is an independent project. Silo is a trademark of Silo Media
          L.L.C., which does not sponsor or endorse Granary.
        </p>
      </footer>
    </div>
  );
}
