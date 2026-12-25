// Names, units, limits and times used by the page, all in one place.

/** Every metric. `line` is its name in a chart, if that is another one. `max` is the end of the scale; `warning` and `critical` colour it. */
export const METRICS = {
  cpu: { name: "Processor", line: "CPU", unit: "%", max: 100, warning: 70, critical: 90 },
  memp: { name: "Memory", unit: "%", max: 100, warning: 80, critical: 93 },
  disk: { name: "Storage used", unit: "%", max: 100, warning: 80, critical: 92 },
  temp: { name: "Temperature", line: "CPU temperature", unit: "°C", max: 90, warning: 70, critical: 82 },
  load: { name: "Load", unit: "" },
  rx: { name: "In", line: "Network in", unit: "B/s" },
  tx: { name: "Out", line: "Network out", unit: "B/s" },
  rd: { name: "Read", line: "Disk read", unit: "B/s" },
  wr: { name: "Written", line: "Disk write", unit: "B/s" },
  gpu: { name: "Graphics card", line: "GPU", unit: "%", max: 100, warning: 85, critical: 97 },
  gput: { name: "Graphics card temperature", line: "GPU temperature", unit: "°C", max: 100, warning: 80, critical: 92 },
  // For this one, little is bad.
  upsb: { name: "UPS battery", unit: "%", max: 100, warning: 50, critical: 20, low: true },
  upsl: { name: "UPS load", unit: "%", max: 100, warning: 70, critical: 90 },
};

/** Sources that are lists instead of numbers. Tiles name them the way they name metrics. */
export const SOURCES = {
  launcher: "Your services",
  containers: "Containers",
  services: "Services",
  vms: "Virtual machines",
  pools: "Pools",
  drives: "Drives",
  updates: "Updates",
  processes: "Processes",
  shares: "Shares",
  gpus: "Graphics card",
  ups: "UPS",
};

const MINUTE = 60_000;

/** From how many °C a drive is warm, and from how many too hot. */
export const DRIVE_HEAT = { "hard disk": [46, 51], SSD: [60, 70], NVMe: [65, 75] };

/** Lengths of history a chart can show. */
export const HISTORY = {
  "5 min": 5 * MINUTE,
  "15 min": 15 * MINUTE,
  "1 hour": 60 * MINUTE,
  "6 hours": 360 * MINUTE,
  "24 hours": 1440 * MINUTE,
  "7 days": 7 * 1440 * MINUTE,
  "30 days": 30 * 1440 * MINUTE,
};

/** The page keeps this much itself. Longer history is asked from the server. */
export const KEPT_HERE = 60 * MINUTE;

/** Averages by the minute reach back this far. Before that there are averages of a quarter of an hour. */
export const BY_THE_MINUTE = 1440 * MINUTE;

/** So many readings of each container are kept for the small lines in Details. */
export const TRAIL = 60;
/** Without a reading for this long, everything is marked as old. */
export const STALE_AFTER = 5_000;
/** Then the connection is given up and made again, waiting longer each time. */
export const RECONNECT_AFTER = 10_000;
export const LONGEST_WAIT = 10_000;

/** How often the page tells the server that someone is using it. */
export const ACTIVE_EVERY = MINUTE;
/** How often it says that someone still edits, so that agents keep off. */
export const EDITING_EVERY = 20_000;
export const LOG_EVERY = 15_000;
/** A log tile keeps this many lines. */
export const LINES_KEPT = 1000;
/** How long each dashboard stays on a wall display that goes through them. */
export const ROTATE_EVERY = 12_000;
/** How often the page looks for dashboards that were changed elsewhere. */
export const FILES_EVERY = 3_000;
