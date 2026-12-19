"use client";

import { useState } from "react";
import { asset } from "@/lib/site";

const films = ["Ember Season", "Paper Satellites", "Glass Garden"];

export function Scene() {
  const [current, setCurrent] = useState(0);
  const [requested, setRequested] = useState(0);
  const [loaded, setLoaded] = useState([0]);
  const show = (i: number) => {
    setRequested(i);
    if (loaded.includes(i)) setCurrent(i);
  };
  return (
    <>
      <div className="artwork" aria-hidden="true">
        {films.map(
          (name, i) =>
            (requested === i || loaded.includes(i)) && (
              <img
                key={name}
                onLoad={() => {
                  setLoaded((prev) => (prev.includes(i) ? prev : [...prev, i]));
                  if (requested === i) setCurrent(i);
                }}
                onError={() => setRequested(current)}
                data-active={current === i}
                src={asset("/screens/scene-" + i + ".webp")}
                fetchPriority={i === 0 ? "high" : "low"}
                alt=""
              />
            ),
        )}
      </div>
      <div
        className="film-picker"
        role="group"
        aria-label="Choose featured artwork"
      >
        <span aria-live="polite">{films[current]}</span>
        {films.map((film, i) => (
          <button
            key={film}
            aria-label={film}
            aria-pressed={i === current}
            onClick={() => show(i)}
          />
        ))}
      </div>
    </>
  );
}
