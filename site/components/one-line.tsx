"use client";

import { useLayoutEffect, useState } from "react";

type Point = [number, number];
const html = () => document.documentElement;

/** A saved choice wins, otherwise the system setting decides. Also runs inline, before the first paint. */
function remember() {
  let saved;
  try {
    saved = localStorage.getItem("motion");
  } catch {}
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  document.documentElement.dataset.motion = saved || (calm ? "off" : "on");
}

/** A path through the points, every corner rounded with the same radius. */
function bend(points: Point[], radius: number) {
  let d = "M" + points[0];
  points.slice(1).forEach((b, i) => {
    const a = points[i];
    const c = points[i + 2];
    if (!c) {
      d += "L" + b;
      return;
    }
    const towards = ([x, y]: Point) => {
      const length = Math.hypot(x - b[0], y - b[1]) || 1;
      const k = Math.min(radius, length / 2) / length;
      return [b[0] + (x - b[0]) * k, b[1] + (y - b[1]) * k];
    };
    const turn = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    d += `L${towards(a)}A${radius} ${radius} 0 0 ${turn > 0 ? 1 : 0} ${towards(c)}`;
  });
  return d;
}

/** Works out where the line runs. CSS moves it with the scroll position. */
function lay(root: HTMLElement) {
  const $ = (s: string) => root.querySelector<HTMLElement>(s)!;
  const width = root.clientWidth;
  const phone = width <= 900;
  const u = $(".pill").offsetHeight;
  const margin = parseFloat(getComputedStyle($(".tv")).paddingLeft);
  const left = margin + u / 2;
  const right = width - margin - u / 2;
  const spine = phone ? left : margin + 0.3 * width;
  const radius = 1.5 * u;
  const height = (s: string) => $(s).offsetHeight;
  const middle = (s: string) => $(s).offsetTop + $(s).offsetHeight / 2;
  // One pixel over at both ends, so that rounding never leaves a gap between two sections.
  const draw = (section: string, points: Point[]) => {
    points[0][1] -= 1;
    points[points.length - 1][1] += 1;
    root
      .querySelectorAll(section + ">.band path")
      .forEach((p) => p.setAttribute("d", bend(points, radius)));
  };

  const mark = $(".mark");
  const leg = margin + 3.5 * u;
  draw(".hero", [
    [leg, mark.offsetTop + 3.5 * u],
    [leg, height(".hero")],
  ]);

  const tv = middle(".tv .screen");
  const stand = phone ? left : width - margin - 0.3 * width;
  draw(".tv", [
    [leg, 0],
    [leg, tv],
    [stand, tv],
    [stand, height(".tv")],
  ]);

  const pad = $(".pad .controller");
  const below = pad.offsetTop + pad.offsetHeight + 1.3 * u;
  const above = pad.offsetTop - 1.1 * u;
  draw(".pad", [
    ...((phone
      ? [[left, 0], [left, above], [width / 2, above]]
      : [[stand, 0]]) as Point[]),
    [phone ? width / 2 : stand, below],
    [spine, below],
    [spine, height(".pad")],
  ]);

  draw(".speed", [
    [spine, 0],
    [spine, height(".speed")],
  ]);

  const film = middle(".film .screen");
  draw(
    ".film",
    phone
      ? [[left, 0], [left, height(".film")]]
      : [[spine, 0], [spine, film], [left, film], [left, height(".film")]],
  );

  const stage = $(".stage");
  const bar = 0.55 * stage.offsetHeight;
  draw(".seek .stage", [
    [left, 0],
    [left, bar],
    [right, bar],
    [right, stage.offsetHeight],
  ]);
  const track = root.querySelector<SVGPathElement>(".track")!;
  const total = track.getTotalLength();
  const arc = (Math.PI / 2) * radius;
  const set = (s: string, name: string, value: string | number) =>
    $(s).style.setProperty(name, String(value));
  set(".seek", "--a", (bar - radius + arc) / total);
  set(".seek", "--b", (total - (stage.offsetHeight - bar) + radius - arc) / total);
  const thumb = $(".thumb").offsetWidth;
  const edge = phone ? margin : 0;
  set(".seek", "--x0", Math.max(edge, left + radius - thumb / 2) + "px");
  set(".seek", "--x1", Math.min(width - edge, right - radius + thumb / 2) - thumb + "px");

  const library = phone ? height(".lib") - 2.2 * u : middle(".lib .screen");
  draw(".lib", [
    [right, 0],
    [right, library],
    [spine, library],
    [spine, height(".lib")],
  ]);
  draw(".more", [
    [spine, 0],
    [spine, height(".more")],
  ]);

  const end = $(".end .cta");
  const y = end.offsetTop + u / 2;
  root
    .querySelectorAll(".end>.band path")
    .forEach((p) =>
      p.setAttribute(
        "d",
        bend([[spine, -1], [spine, y], [end.offsetLeft + u / 2, y]], radius),
      ),
    );

  // How far along the line the dot reaches a picture, which then lights up.
  for (const [section, box, depth] of [
    [".tv", ".screen", 0],
    [".pad", ".controller", 0.45],
    [".film", ".screen", 0],
    [".lib", ".screen", 0],
  ] as const) {
    const path = root.querySelector<SVGPathElement>(section + ">.band path")!;
    const length = path.getTotalLength();
    const el = $(section + " " + box);
    let at = 0;
    for (; at < length; at += 8) {
      const p = path.getPointAtLength(at);
      if (
        p.x >= el.offsetLeft - u / 2 &&
        p.x <= el.offsetLeft + el.offsetWidth + u / 2 &&
        p.y >= el.offsetTop - u / 2 + depth * el.offsetHeight
      )
        break;
    }
    set(section, "--on", ((100 * at) / length).toFixed(1) + "%");
  }
}

/** The line behind a section and the dot that draws it. */
export function Band({ track = false }) {
  return (
    <svg className="band" aria-hidden="true">
      {track && <path className="track" />}
      <path className="line" pathLength="1" />
      <path className="dot" pathLength="1" />
    </svg>
  );
}

export function MotionSwitch() {
  const [on, setOn] = useState(false);
  useLayoutEffect(() => {
    // A link from the docs brings no inline script with it.
    if (!html().dataset.motion) remember();
    setOn(html().dataset.motion === "on");
    const root = document.querySelector<HTMLElement>(".landing")!;
    const observer = new ResizeObserver(() => lay(root));
    observer.observe(root);
    return () => observer.disconnect();
  }, []);
  return (
    <>
      <script
        type={typeof window === "undefined" ? "text/javascript" : "text/plain"}
        suppressHydrationWarning
        dangerouslySetInnerHTML={{ __html: `(${remember})()` }}
      />
      <button
        className="motion"
        role="switch"
        aria-checked={on}
        onClick={() => {
          html().dataset.motion = on ? "off" : "on";
          setOn(!on);
          try {
            localStorage.setItem("motion", on ? "off" : "on");
          } catch {
            // Private windows may refuse storage. The switch still works for this visit.
          }
        }}
      >
        Motion <i />
      </button>
    </>
  );
}
