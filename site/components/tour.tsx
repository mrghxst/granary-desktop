"use client";

import { useRef, useState } from "react";
import { ArrowLeft, ArrowRight, Maximize2, X } from "lucide-react";
import { asset } from "@/lib/site";

const screens = [
  [
    "home",
    "Home",
    "Resume a film or explore a whole row. Reload from Silo brings back your profile’s saved order.",
    "Paper Satellites above a row of films with watch progress",
  ],
  [
    "library",
    "Library",
    "Jump to a letter, filter by studio or let Shuffle pick what plays next.",
    "Movie posters in the native library with filters and an alphabet rail",
  ],
  [
    "detail",
    "Movie",
    "Choose the audio track, subtitles and streaming quality before you press play.",
    "Northern Lights with audio, subtitle and quality controls",
  ],
  [
    "player",
    "Playback",
    "Check how the file is playing and see chapter breaks before you seek.",
    "Direct Play indicator and chapter marks over a moonlit sky",
  ],
  [
    "subtitles",
    "Subtitles",
    "Search the available tracks without leaving the film.",
    "Subtitle search and language list over Paper Satellites",
  ],
  [
    "audiobook",
    "Audiobooks",
    "Pick a chapter, adjust narration speed or set a sleep timer.",
    "The Quiet Orchard with the chapter list open",
  ],
  [
    "book",
    "Reader",
    "Read EPUB chapters on sepia, light or dark paper. The reader also opens PDFs and CBZ comics.",
    "Illustrated EPUB chapter in the sepia reading theme",
  ],
  [
    "settings",
    "Settings",
    "Find a preference by typing its name. Local settings stay available before sign-in.",
    "Searchable Settings with theme and automatic update options",
  ],
] as const;

export function Tour() {
  const [index, setIndex] = useState(0);
  const dialog = useRef<HTMLDialogElement>(null);
  const [id, name, description, alt] = screens[index];
  function step(by: number) {
    setIndex((i) => (i + by + screens.length) % screens.length);
  }
  const arrows = (
    <div className="stepper">
      <button aria-label="Previous screenshot" onClick={() => step(-1)}>
        <ArrowLeft />
      </button>
      <button aria-label="Next screenshot" onClick={() => step(1)}>
        <ArrowRight />
      </button>
    </div>
  );
  const picture = (
    <img
      key={id}
      src={asset("/screens/" + id + ".webp")}
      alt={alt}
      width={1440}
      height={["player", "subtitles", "audiobook"].includes(id) ? 810 : 900}
    />
  );
  return (
    <section
      id="tour"
      className="wrap tour"
      aria-label="Screenshot gallery"
      onKeyDown={(e) => {
        if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
        if (e.target instanceof HTMLElement && e.target.closest(".enlarged"))
          return;
        e.preventDefault();
        step(e.key === "ArrowRight" ? 1 : -1);
      }}
    >
      <div className="selector">
        <div className="choices">
          {screens.map((screen, i) => (
            <button
              key={screen[0]}
              aria-pressed={i === index}
              onClick={() => setIndex(i)}
            >
              {screen[1]}
            </button>
          ))}
        </div>
        {arrows}
      </div>
      <button
        className="preview"
        aria-label={"Enlarge " + name + " screenshot"}
        onClick={() => dialog.current?.showModal()}
      >
        {picture}
        <span>
          <Maximize2 size={18} />
        </span>
      </button>
      <div className="caption" aria-live="polite">
        <strong>{name}</strong> {description}
      </div>
      <dialog ref={dialog} aria-label="Full size screenshots">
        <div className="viewer-bar">
          <strong aria-live="polite">{name}</strong>
          {arrows}
          <button
            aria-label="Close gallery"
            onClick={() => dialog.current?.close()}
          >
            <X />
          </button>
        </div>
        <div
          key={id}
          className="enlarged"
          tabIndex={0}
          role="region"
          aria-label="Scroll to inspect screenshot"
        >
          {picture}
        </div>
      </dialog>
    </section>
  );
}
