import Link from "next/link";
import { ArrowRight, ArrowUpRight, Download } from "lucide-react";
import { GithubIcon } from "@/components/github-icon";
import { Tour } from "@/components/tour";
import { Scene } from "@/components/scene";
import { asset, releases, repo } from "@/lib/site";

const guides = [
  [
    "HDR and displays",
    "Match the refresh rate to a film, tune HDR for each screen and restore your desktop when playback ends.",
    "hdr-and-displays",
  ],
  [
    "Home and libraries",
    "Arrange shelves, watch trailers in the player and right-click an episode to play it or mark it watched.",
    "browsing",
  ],
  [
    "Audio and receivers",
    "Choose an output and speaker layout, or send TrueHD and DTS-HD to a compatible receiver with WASAPI passthrough.",
    "audio",
  ],
  [
    "Seekr.tv previews",
    "Hover over the timeline to find a scene before you jump. Use your own Seekr key for films and episodes, even without previews on your server.",
    "playback/#seek-previews",
  ],
  [
    "Streaming quality",
    "See why Silo chose Direct Play, Direct Stream or transcoding. Set a bitrate limit for a slower connection.",
    "streaming-quality",
  ],
  [
    "Watch Together",
    "Start a room and share its code. When someone pauses or seeks, the rest of the room follows.",
    "watch-together",
  ],
  [
    "Books and manga",
    "Listen across files on one timeline. Follow EPUB footnotes without losing your place, or read PDFs and CBZ comics.",
    "audiobooks-and-reading",
  ],
  [
    "Privacy and updates",
    "Granary runs without telemetry. Learn how it handles sign-ins, optional Seekr previews and update checks.",
    "faq",
  ],
  [
    "Keyboard shortcuts",
    "Switch tracks, jump between chapters and toggle the mini player. Press F1 during playback for the full list.",
    "shortcuts",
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
              Watch films in 4K HDR, listen to audiobooks and pick up where you
              left off.
            </p>
            <div className="actions">
              <DownloadLink />
              <Link href="/docs/installation">
                Setup guide <ArrowRight size={17} />
              </Link>
            </div>
            <small>Windows 11 x64 · Open source · Requires a Silo server</small>
          </div>
          <Scene />
        </div>
        <Tour />
        <section className="wrap capabilities" id="features">
          <h2>Inside Granary 3</h2>
          <p>
            Granary connects to your own{" "}
            <a href="https://github.com/Silo-Server/silo-server">Silo server</a>
            . Rust and Slint power the desktop interface. Video plays through
            libmpv with Direct3D 11 hardware decoding on supported systems.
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
              release checksum. The Windows installer is unsigned.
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
