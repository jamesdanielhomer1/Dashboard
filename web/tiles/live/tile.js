// A tile that anything with a web request can fill. Settings: style and address, and who fills
// it: updated_by with url or script, and every, in seconds.

import { api, SCRIPT_PATIENCE } from "../../api.js";
import { openComposer } from "../../composer.js";
import { h, setText, toast } from "../../dom.js";
import { duration } from "../../format.js";
import { pageLink } from "../../things.js";
import { APPROVED, approve } from "../script/tile.js";
import { agent, isPage, VIEWS } from "./views.js";

const USUAL_EVERY = 30;
const LONG = ["table", "log", "checklist", "status", "timeline", "chart", "html"];
/** What an agent task shows before anything was sent. */
const NEW_TASK = { title: "New agent task", status: "queued", summary: "Waiting for the first update." };
/** What its own HTML gets of the look. */
const COLOURS = ["text", "muted", "accent", "ok", "warning", "critical", "link", "card", "edge", "font", "size"];

/** The address of the page with its own HTML. The look goes along behind the #. */
function pageOf(address, updated) {
  const style = getComputedStyle(document.documentElement);
  const look = new URLSearchParams(COLOURS.map((name) => [`--${name}`, style.getPropertyValue(`--${name}`).trim()]));
  look.set("color-scheme", style.colorScheme);
  return `/api/live/${address}/page?${updated}#${look}`;
}

/** How long ago something was, to the second at first. */
const since = (ms) => (ms < 60_000 ? `${Math.floor(ms / 1000)}s` : duration(ms));
const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

export default {
  title: ({ address, style }, feed) => (style !== "agent" && feed?.live[address]?.data.title) || (style === "agent" ? "Agent task" : "Live tile"),
  least: [170, 150, 360],
  leastOf: ({ style = "text" }) => (style === "agent" ? [330, 430] : LONG.includes(style) ? [170, 150] : [170, 150, 360]),
  metrics: () => [],

  create(body, settings, page) {
    const { style = "text", address, updated_by: by = "push", url, script, every = USUAL_EVERY } = settings;
    const { feed } = page;
    const inside = h("div", { class: `fill ${style}` });
    const links = h("p", { class: "links", hidden: true });
    const state = h("span");
    const foot = h("div", { class: "live-foot" }, state, h("button", { class: "link", title: "Address, token and test update", onclick: () => compose() }, address));
    const compose = () => openComposer(address, style);
    body.append(inside, links, foot);
    let shown;
    let frame = null;
    let frameOf = null;
    /** What the frame gets when it is ready, which may be newer than what it was made for. */
    let newest = {};
    let asked = -Infinity;
    let busy = false;
    let stopped = false;
    /** The server does not know yet that this person approved it. */
    let held = false;
    let problem = "";

    const answer = (question, option) =>
      api("POST", `live/${address}/answer`, { question, option }).then((said) => toast(`Answer sent: ${said.answer}`), fail);

    /** Its own HTML is a page in a frame, which stays while only the data changes. */
    function drawPage({ data }) {
      const html = data.html ?? "";
      newest = data.data ?? {};
      const send = () => frame.contentWindow?.postMessage(newest, "*");
      if (frame && frameOf === html) return send();
      frameOf = html;
      frame = h("iframe", { sandbox: "allow-scripts", title: "Custom tile", src: pageOf(address, Date.now()), onload: send });
      inside.replaceChildren(frame);
    }
    const restyled = () => {
      frameOf = null;
      shown = undefined;
      update();
    };
    addEventListener("themechange", restyled);

    function draw(live, now) {
      const focus = inside.contains(document.activeElement) ? document.activeElement.dataset.key : null;
      const known = live?.kind === style ? live : null;
      const scrolled = [...inside.querySelectorAll(".log, .work, .steps")].map((el) => el.scrollTop);
      if (live && !known && live.updated) {
        inside.replaceChildren(h("div", { class: "nothing" }, h("p", {}, `What was sent to this address is for the style ${live.kind}.`), h("button", { class: "button", onclick: () => api("POST", `live/${address}`, { style, again: true }).catch(fail) }, "Start again")));
      } else if (held) {
        inside.replaceChildren(
          h("p", {}, h("b", {}, by === "url" ? "You have not approved this address yet." : "You have not approved this script yet."), by === "url" ? " This server would ask it with your rights." : " It would run with your rights. Read it first."),
          h("pre", { class: "held", tabindex: "0", "aria-label": by === "url" ? "The address" : "The script" }, by === "url" ? url : script),
          h("button", { class: "button main", onclick: () => approve(by === "url" ? { url } : { script }).catch(fail) }, "Approve"),
        );
      } else if (style === "agent") {
        inside.replaceChildren(...agent(known?.updated ? known.data : NEW_TASK, known?.updated ? known : { began: now, ended: now }, now, answer));
      } else if (!known?.updated) {
        inside.replaceChildren(h("div", { class: "nothing" }, h("p", {}, "Nothing sent yet."), by === "push" && h("button", { class: "button", onclick: compose }, "Send a test update")));
      } else if (style === "html") drawPage(known);
      else inside.replaceChildren(...[VIEWS[style](known.data)].flat());
      if (style !== "html" || !known?.updated) frame = frameOf = null;
      const more = (known?.data.links ?? []).filter((link) => isPage(link.url));
      links.hidden = !more.length;
      links.replaceChildren(...more.map((link) => pageLink(link.url, {}, link.label ?? link.url)));
      inside.querySelectorAll(".log, .work, .steps").forEach((el, i) => (el.scrollTop = scrolled[i] ?? 0));
      if (style === "log") inside.firstChild.scrollTop = inside.firstChild.scrollHeight;
      if (focus) [...inside.querySelectorAll("[data-key]")].find((el) => el.dataset.key === focus)?.focus();
    }

    async function ask() {
      busy = true;
      asked = performance.now();
      try {
        const said = await api("POST", `live/${address}/run`, { style, every, ...(by === "url" ? { url } : { script }) }, SCRIPT_PATIENCE);
        held = Boolean(said.held);
        // Someone may approve it on another device.
        if (held) asked = performance.now() + 60_000;
        problem = "";
      } catch (error) {
        problem = `${error.message} ${error.hint ?? ""}`;
      } finally {
        busy = false;
        if (!stopped) update();
      }
    }
    const goOn = () => (asked = -Infinity);
    document.addEventListener(APPROVED, goOn);

    function update() {
      const ready = by === "url" ? url : by === "script" && script;
      if (ready && !busy && !document.hidden && performance.now() - asked >= every * 1000) ask();
      const live = feed.live[address];
      const now = feed.serverNow(performance.now()) ?? Date.now();
      // An agent at work shows how long it has been at it.
      const minute = style === "agent" && live && !live.ended ? Math.floor(now / 60_000) : 0;
      const next = JSON.stringify([live?.updated, live?.kind, live?.data.questions, held, minute]);
      if (next !== shown) {
        shown = next;
        draw(live, now);
      }
      const ago = live?.updated ? Math.max(0, now - live.updated) : null;
      const late = live?.data.stall_after && ago > live.data.stall_after * 1000 && !live.ended;
      const from = { url: `Checks a URL every ${every} s`, script: `Script, every ${every} s` }[by];
      const when = ago === null ? "" : ago < 4000 ? "just now" : `${since(ago)} ago`;
      setText(state, late ? `Stalled: no update for ${since(ago)}` : ago === null ? (from ?? "") : `${from ? `${from}, updated` : "Updated"} ${when}`);
      state.classList.toggle("bad", Boolean(late));
      return { problem: problem || (by !== "push" && live?.problem) || "" };
    }

    return {
      update,
      stop() {
        stopped = true;
        removeEventListener("themechange", restyled);
        document.removeEventListener(APPROVED, goOn);
      },
    };
  },
};
