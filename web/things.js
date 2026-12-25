// Containers, services, virtual machines, pools and drives: what the tiles, the search and the details share.
// A thing is known by its kind and name, such as "container:films".

import { h, icon } from "./dom.js";
import { join, level, storage } from "./format.js";

const LEVELS = {
  running: "ok",
  healthy: "ok",
  starting: "busy",
  restarting: "warning",
  stopping: "busy",
  "shutting down": "busy",
  paused: "warning",
  unhealthy: "warning",
  warning: "warning",
  errors: "warning",
  degraded: "warning",
  failed: "critical",
  failing: "critical",
  crashed: "critical",
  missing: "critical",
};

/** "ok", "busy", "warning", "critical", or "off" for what is not running and need not. */
export const levelOf = (state) => LEVELS[state] ?? "off";

const ORDER = ["critical", "warning", "busy", "ok", "off"];

/** What needs a look comes first, and what is off comes last. */
export const inOrder = (things) => things.toSorted((a, b) => ORDER.indexOf(levelOf(a.state)) - ORDER.indexOf(levelOf(b.state)));

/** The state as a dot and a word. */
export const stateOf = (state) => h("span", { class: "state", "data-level": levelOf(state) }, state);

/** The state as a dot alone, for beside a name. */
export const dotOf = (state) => h("span", { class: "dot", "data-level": levelOf(state) });
/** The state as a word alone. It has a colour where someone should look. */
export const wordOf = (state) => h("span", { class: `word ${levelOf(state)}` }, state);

export const KIND_NAMES = { container: "Container", service: "Service", vm: "Virtual machine", pool: "Pool", drive: "Drive" };

/** Which list of which source holds a kind of thing. */
const KINDS = {
  container: ["containers", (details) => details],
  service: ["services", (details) => details.services],
  vm: ["vms", (details) => details],
  pool: ["pools", (details) => details],
  drive: ["drives", (details) => details],
};

/** What a tile with the setting `show` can show: the kind of thing, and its name in a menu and in a title. */
export const SHOWN = {
  containers: { kind: "container", label: "Containers", words: "containers" },
  services: { kind: "service", label: "Services", words: "services" },
  vms: { kind: "vm", label: "Virtual machines", words: "virtual machines" },
};

/** All things of a kind. Empty while they are not known. */
export function listOf(feed, kind) {
  const [source, list] = KINDS[kind];
  const { details } = feed.source(source);
  return details ? list(details) : [];
}

/** Why the list of a kind is old, or nothing while it is fresh. */
export function troubleOf(feed, kind) {
  const { state, error } = feed.source(KINDS[kind][0]);
  if (state === "error") return error;
  return state === "absent" ? "this server no longer reports it" : "";
}

/** Whether there is a newer image for a container: true, false, or null if nobody knows. */
export function newerImage(feed, { image, digests = [] }) {
  const { state, details } = feed.source("images");
  // Someone may have switched this off since.
  if (state === "absent") return null;
  return details?.find((one) => one.image === image && one.digests.join() === digests.join())?.newer ?? null;
}

export const timersOf = (feed) => feed.source("services").details?.timers ?? [];
export const launcherOf = (feed) => feed.source("launcher").details ?? { list: [], problem: null };

/** Splits "container:films" into its kind and name. */
export function split(of) {
  const at = of?.indexOf(":") ?? -1;
  return at < 0 ? [of ?? null, null] : [of.slice(0, at), of.slice(at + 1)];
}

/** The thing with this name, or undefined. */
export function find(feed, of) {
  const [kind, name] = split(of);
  return kind in KINDS ? listOf(feed, kind).find((thing) => thing.name === name) : undefined;
}

/** How a thing is, for knowing when the answer to "what can be done to it" is out of date. */
export const wayOf = ({ state = "", boot = "", can = [] } = {}) => [state, boot, ...can].join(" ");

/** What fits a word that was typed, in any of the texts. */
export const fits = (word, ...texts) => texts.some((text) => text?.toLowerCase().includes(word.trim().toLowerCase()));

/** Where to find a web page, as seen from this browser. Null if it is only for the server itself. */
export function addressOf(page, here = location.hostname) {
  const onServer = ["localhost", "127.0.0.1", "[::1]"].includes(here);
  if (page.local && !onServer) return null;
  const host = page.host ?? here;
  const usual = page.secure ? 443 : 80;
  const wrapped = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
  const port = page.port && page.port !== usual ? `:${page.port}` : "";
  return `${page.secure ? "https" : "http"}://${wrapped}${port}${page.path || "/"}`;
}

/** A link that opens a web page in a new tab. */
export const pageLink = (address, props, ...children) => h("a", { href: address, target: "_blank", rel: "noopener noreferrer", ...props }, ...children);

/** How full something is: a bar and the words below it. Only the size when the rest is not known. */
export function spaceOf(used, free, size = used + free) {
  if (used === null) return [h("p", { class: "muted" }, join(storage(size)))];
  const share = size ? (used / size) * 100 : 0;
  const fill = h("i");
  fill.style.width = `${Math.min(100, share)}%`;
  const words = [`${join(storage(used))} of ${join(storage(size))} used`, free !== null && `${join(storage(free))} free`];
  return [h("div", { class: "meter thin", "data-level": level("disk", share) }, fill), h("p", { class: "muted" }, words.filter(Boolean).join(", "))];
}

export const outside = () => icon("out");
