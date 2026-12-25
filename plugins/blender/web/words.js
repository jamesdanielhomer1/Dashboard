// What the page says about jobs, frames and colours. Only words and numbers, no page
// elements, so `node --test` can check it.

/** For each status of a job: the mark of the dashboard, and its word. */
const STATES = {
  asking: ["blocked", "Needs you"],
  queued: ["queued", "Waiting"],
  running: ["running", "Running"],
  done: ["done", "Done"],
  failed: ["failed", "Failed"],
  cancelled: ["cancelled", "Cancelled"],
};
export const markOf = (job) => STATES[job.status]?.[0] ?? "queued";
export const wordOf = (job) => STATES[job.status]?.[1] ?? job.status;

export const isOver = (job) => ["done", "failed", "cancelled"].includes(job.status);
export const isBusy = (job) => job.status === "queued" || job.status === "running";

/** First what needs a person, then what runs, then what waits, then what is over, newest first. */
export function inOrder(jobs) {
  const place = (job) => (isOver(job) ? 3 : ["asking", "running", "queued"].indexOf(job.status));
  return [...jobs].sort((a, b) => place(a) - place(b) || (isOver(a) ? b.id - a.id : 0));
}

/** "12s", "4m 5s", "2h 5m", "3d 1h" */
export function time(ms) {
  const all = Math.max(0, Math.round(ms / 1000));
  const [days, hours, minutes, seconds] = [Math.floor(all / 86_400), Math.floor(all / 3600) % 24, Math.floor(all / 60) % 60, all % 60];
  if (days) return `${days}d ${hours}h`;
  if (hours) return `${hours}h ${minutes}m`;
  return minutes ? `${minutes}m ${seconds}s` : `${seconds}s`;
}

/** How long a job took, or has been running. Empty before it starts. */
export const took = (job, now) => (job.started ? time((job.ended ?? now) - job.started) : "");

/** The time that is left, from the frames that are done. Null while that is only a guess. */
export function left(job, now) {
  if (job.status !== "running" || !job.started || !(job.percent >= 5)) return null;
  return ((now - job.started) / job.percent) * (100 - job.percent);
}

/** What a render is doing now. */
export function doing(job) {
  const p = job.progress;
  if (job.status !== "running" || !p) return "";
  const frame = p.last > p.first ? `Frame ${p.frame}, ${p.first} to ${p.last}` : `Frame ${p.frame}`;
  return p.samples ? `${frame}, sample ${p.sample} of ${p.samples}` : frame;
}

export const byWhom = (by) => (by.kind === "agent" ? `${by.name}, an agent` : by.name);

/** The frames of a render that have a picture. Of a long one the program tells only the ends. */
export function framesOf(job) {
  const list = job.frame_list ?? [];
  if (list.length === job.pictures) return list;
  return Array.from({ length: list[1] - list[0] + 1 }, (_, i) => list[0] + i);
}

/** The picture to show at a frame: this one, or the last one before it, or the first. */
export function nearest(frames, frame) {
  let best = frames[0] ?? null;
  for (const at of frames) if (at <= frame) best = at;
  return best;
}

/** "5", "1-48", "1 to 48" and "1, 48" as [first, last]. Null for anything else. */
export function readFrames(text) {
  const found = /^\s*(\d+)\s*(?:(?:-|–|to|,|\s)\s*(\d+)\s*)?$/.exec(text);
  if (!found) return null;
  const [first, last] = [Number(found[1]), Number(found[2] ?? found[1])];
  return last < first ? null : [first, last];
}

// Blender keeps colours as amounts of light. Screens and "#cc4400" have them bent.
const bend = (v) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
const unbend = (v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);

export const toHex = (color) => `#${color.map((v) => Math.round(bend(Math.min(1, Math.max(0, v))) * 255).toString(16).padStart(2, "0")).join("")}`;
export const fromHex = (hex) => [1, 3, 5].map((i) => Math.round(unbend(parseInt(hex.slice(i, i + 2), 16) / 255) * 1e5) / 1e5);

export const count = (n, one, many = `${one}s`) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;
