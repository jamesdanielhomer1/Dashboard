// Turns numbers and times into words.

import { METRICS } from "./settings.js";

const two = (n) => String(n).padStart(2, "0");

/** Splits a size into number and unit, in steps of `step`. */
function scaled(value, step, units) {
  let i = 0;
  while (Math.abs(value) >= step && i < units.length - 1) {
    value /= step;
    i++;
  }
  const digits = i === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return [value.toFixed(digits), units[i]];
}

/** Memory, which is counted in powers of two. */
export const memory = (bytes) => scaled(bytes, 1024, ["B", "KiB", "MiB", "GiB", "TiB"]);
/** Storage, which is counted in powers of ten. */
export const storage = (bytes) => scaled(bytes, 1000, ["B", "kB", "MB", "GB", "TB", "PB"]);
export const rate = (bytes) => scaled(bytes, 1000, ["B/s", "kB/s", "MB/s", "GB/s"]);
const bits = (bytes) => scaled(bytes * 8, 1000, ["bit/s", "kbit/s", "Mbit/s", "Gbit/s"]);

/** A metric's value as [number, unit]. An unknown value is a dash, never a zero. */
export function metric(name, value, unit = METRICS[name].unit) {
  if (value === null || value === undefined) return ["–", ""];
  if (unit === "bit/s") return bits(value);
  if (unit === "°F") return [(value * 1.8 + 32).toFixed(1), unit];
  if (unit === "B/s") return rate(value);
  if (unit === "°C") return [value.toFixed(1), unit];
  if (unit === "%") return [value.toFixed(0), unit];
  return [value.toFixed(2), unit];
}

/** "17%", "47.3°C", "9.90 MB/s" */
export function join([number, unit]) {
  return ["%", "°C", "°F", ""].includes(unit) ? number + unit : `${number} ${unit}`;
}

/** "2.69 of 15.7 GiB", or "900 MiB of 15.7 GiB". */
export const outOf = (part, all) => `${part[1] === all[1] ? part[0] : join(part)} of ${join(all)}`;

/** "ok", "warning" or "critical". A tile can have limits of its own. */
export function level(name, value, { warning, critical } = METRICS[name]) {
  if (value === null || value === undefined) return "ok";
  if (METRICS[name].low) return value <= critical ? "critical" : value <= warning ? "warning" : "ok";
  return value >= critical ? "critical" : value >= warning ? "warning" : "ok";
}

/** "12d 4h", "3h 20m", "5m", "less than a minute" */
export function duration(ms) {
  const minutes = Math.floor(Math.max(0, ms) / 60_000);
  const [d, hours, m] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
  if (d) return `${d}d ${hours}h`;
  if (hours) return `${hours}h ${m}m`;
  return m ? `${m}m` : "less than a minute";
}

export function clock(at, seconds = false) {
  const d = new Date(at);
  return `${two(d.getHours())}:${two(d.getMinutes())}${seconds ? `:${two(d.getSeconds())}` : ""}`;
}

/** "24 Dec" */
export const dayOf = (at) => new Date(at).toLocaleDateString(undefined, { day: "numeric", month: "short" });

/** The time, with the day in front if it was not today. */
export function moment(at, now = Date.now()) {
  const day = new Date(at);
  if (day.toDateString() === new Date(now).toDateString()) return clock(at);
  return `${dayOf(at)} ${clock(at)}`;
}
