"use client";

import { useLayoutEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Maximize2,
  ZoomIn,
  ZoomOut,
  X,
} from "lucide-react";
import { asset } from "@/lib/site";

const screens = [
  [
    "home",
    "Home",
    "Resume a film or explore a whole row. Arrange Home rows to match the libraries in your sidebar.",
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
  const viewport = useRef<HTMLDivElement>(null);
  const [zoom, setZoom] = useState(false);
  useLayoutEffect(() => {
    const el = viewport.current;
    if (zoom) el?.focus({ preventScroll: true });
    if (el)
      el.scrollTo(
        zoom ? (el.scrollWidth - el.clientWidth) / 2 : 0,
        zoom ? (el.scrollHeight - el.clientHeight) / 2 : 0,
      );
  }, [zoom, id]);

  function step(by: number) {
    setZoom(false);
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
    <section id="tour" className="wrap tour" aria-label="Screenshot gallery">
      <div className="selector">
        <div
          className="choices"
          role="group"
          aria-label="Screenshots"
          onKeyDown={(e) => {
            if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
            e.preventDefault();
            const buttons = Array.from(
              e.currentTarget.querySelectorAll("button"),
            );
            const from = buttons.indexOf(e.target as HTMLButtonElement);
            const next =
              (from + (e.key === "ArrowRight" ? 1 : -1) + buttons.length) %
              buttons.length;
            setIndex(next);
            buttons[next].focus();
          }}
        >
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
      <dialog
        ref={dialog}
        onClose={() => setZoom(false)}
        aria-label="Full size screenshots"
      >
        <div className="viewer-bar">
          <strong aria-live="polite">{name}</strong>
          {arrows}
          <button
            aria-label={zoom ? "Fit screenshot" : "Zoom in"}
            onClick={() => setZoom(!zoom)}
          >
            {zoom ? <ZoomOut /> : <ZoomIn />}
          </button>
          <button
            aria-label="Close gallery"
            onClick={() => dialog.current?.close()}
          >
            <X />
          </button>
        </div>
        <div
          ref={viewport}
          className="enlarged"
          data-zoom={zoom}
          tabIndex={zoom ? 0 : -1}
          role="region"
          aria-label={zoom ? "Scroll to inspect screenshot" : name}
        >
          {picture}
        </div>
      </dialog>
    </section>
  );
}
