/** Measured with scripts/compare-apps.py on 2026-12-30; the method and limits are in content/docs/performance.mdx. */
export type Chart = { title: string; unit: string; rows: [string, number][] };

export const charts: Chart[] = [
  {
    title: "From launch to the profile picker",
    unit: "s",
    rows: [
      ["Granary 3.11 (demo library)", 0.4],
      ["Nuvio 1.1", 3.1],
    ],
  },
  {
    title: "Memory with the Home page open",
    unit: "MB",
    rows: [
      ["Granary 3.11 (demo library)", 409],
      ["Emby Theater 2.330 (real library)", 619],
    ],
  },
  {
    title: "Processor use, 4K HDR film",
    unit: "%",
    rows: [
      ["Granary 3.11", 1.9],
      ["mpv 0.40-dev", 1.6],
      ["Microsoft Edge 159", 3.4],
    ],
  },
  {
    title: "Memory, 4K HDR film",
    unit: "GB",
    rows: [
      ["Granary 3.11", 1.9],
      ["mpv 0.40-dev", 0.5],
      ["Microsoft Edge 159", 0.7],
    ],
  },
];
