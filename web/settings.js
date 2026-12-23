// Names, units, limits and times used by the page, all in one place.

/** Every metric. `max` is the end of the scale; `warning` and `critical` colour it. */
export const METRICS = {
  cpu: { name: "Processor", unit: "%", max: 100, warning: 70, critical: 90 },
  memp: { name: "Memory", unit: "%", max: 100, warning: 80, critical: 93 },
  disk: { name: "Storage used", unit: "%", max: 100, warning: 80, critical: 92 },
  temp: { name: "Temperature", unit: "°C", max: 90, warning: 70, critical: 82 },
  load: { name: "Load", unit: "" },
  rx: { name: "In", unit: "B/s" },
  tx: { name: "Out", unit: "B/s" },
  rd: { name: "Read", unit: "B/s" },
  wr: { name: "Written", unit: "B/s" },
};

const MINUTE = 60_000;

/** Lengths of history a chart can show. */
export const HISTORY = {
  "5 min": 5 * MINUTE,
  "15 min": 15 * MINUTE,
  "1 hour": 60 * MINUTE,
  "6 hours": 360 * MINUTE,
  "24 hours": 1440 * MINUTE,
};

/** The page keeps this much itself. Longer history is asked from the server. */
export const KEPT_HERE = 60 * MINUTE;

/** Without a reading for this long, everything is marked as old. */
export const STALE_AFTER = 5_000;
/** Then the connection is given up and made again, waiting longer each time. */
export const RECONNECT_AFTER = 10_000;
export const LONGEST_WAIT = 10_000;

/** How often the page tells the server that someone is using it. */
export const ACTIVE_EVERY = MINUTE;
export const LOG_EVERY = 15_000;

/**
 * The dashboard, in the names the YAML files will use. Tiles for hardware this server does
 * not have are left out.
 */
export const OVERVIEW = {
  title: "Overview",
  rows: [
    {
      columns: [
        { type: "stat", title: "Processor", metric: "cpu" },
        { type: "stat", title: "Memory", metric: "memp" },
        { type: "stat", title: "Storage", metric: "disk" },
        { type: "stat", title: "Temperature", metric: "temp" },
      ],
    },
    {
      columns: [
        {
          rows: [
            {
              tabs: [
                { type: "chart", title: "Load", metrics: ["cpu", "memp", "temp"], history: "15 min" },
                { type: "chart", title: "Network", metrics: ["rx", "tx"], history: "15 min" },
                { type: "chart", title: "Drives", metrics: ["rd", "wr"], history: "15 min" },
              ],
            },
            { type: "audit", title: "Action log" },
          ],
        },
        {
          rows: [
            { type: "system", title: "System" },
            { type: "filesystems", title: "File systems" },
          ],
        },
      ],
    },
  ],
};
