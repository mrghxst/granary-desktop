"use client";

import { useState } from "react";
import { asset } from "@/lib/site";

const films = ["Ember Season", "Paper Satellites", "Glass Garden"];

export function Scene() {
  const [current, setCurrent] = useState(0);
  return (
    <>
      <div className="artwork" aria-hidden="true">
        {films.map((name, i) => (
          <img
            key={name}
            data-active={current === i}
            src={asset("/screens/scene-" + i + ".webp")}
            fetchPriority={i === 0 ? "high" : "low"}
            alt=""
          />
        ))}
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
            onClick={() => setCurrent(i)}
          />
        ))}
      </div>
    </>
  );
}
