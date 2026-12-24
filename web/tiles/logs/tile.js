// A log, line by line as it is written. Setting: source.

import { h, icon, setText } from "../../dom.js";
import { clock, moment } from "../../format.js";
import { waitBefore } from "../../live.js";
import { find, listOf, split } from "../../things.js";
import { follows, Lines, passes } from "./lines.js";

/** A list of all logs to choose from. */
export function logChoice(feed, chosen, picked) {
  const group = (label, kind) => {
    const names = listOf(feed, kind).map((thing) => thing.name);
    return names.length > 0 && h("optgroup", { label }, names.map((name) => h("option", { value: `${kind}:${name}`, selected: chosen === `${kind}:${name}` }, name)));
  };
  const usual = { selected: follows("selected", picked) === picked && picked ? `Selected: ${split(picked)[1]}` : "What is selected", all: "All sources", kernel: "Kernel" };
  const [kind, name] = split(chosen);
  const missing = name && !listOf(feed, kind).some((thing) => thing.name === name);
  return h(
    "select",
    { "aria-label": "Which log" },
    Object.entries(usual).map(([value, words]) => h("option", { value, selected: chosen === value }, words)),
    missing && h("option", { value: chosen, selected: true }, name),
    [group("Containers", "container"), group("Services", "service")].filter(Boolean),
  );
}

const nameOf = (source) => split(source)[1] ?? { all: "everything", kernel: "the kernel" }[source];
const kindOf = (level) => (level <= 3 ? "error" : level === 4 ? "caution" : "");

export default {
  title: ({ source = "selected" }) => (source === "selected" ? "Logs" : source === "all" ? "Log of everything" : `Log of ${nameOf(source)}`),
  least: [280, 200],
  metrics: () => [],

  create(body, settings, page) {
    let source = settings.source ?? "selected";
    let following = null;
    let socket = null;
    let timer = null;
    let tries = 0;
    let paused = false;
    let problem = "";
    /** Set when the log came to its end: how the thing was then. A change opens it again. */
    let ended = null;
    const lines = new Lines();
    /** The number of the first line that is not drawn yet. */
    let drawn = 0;

    const choice = h("span", { class: "choose" });
    const level = h("select", { class: "level", "aria-label": "Which lines", onchange: () => (level.classList.toggle("chosen", level.value !== "all"), redraw()) }, [["all", "All levels"], ["warnings", "Warnings"], ["errors", "Errors"]].map(([value, words]) => h("option", { value }, words)));
    const word = h("input", { class: "input filter", type: "search", placeholder: "Search log", "aria-label": "Search the log", oninput: () => redraw() });
    const pause = h("button", { class: "button square small", onclick: () => hold(!paused) });
    const paper = h("div", { class: "log", tabindex: "0", role: "region", "aria-label": "Lines of the log" });
    const note = h("p", { class: "note", role: "status" });
    body.append(h("div", { class: "bar" }, choice, level, word, pause), paper, note);

    let choices = "";
    /** The list of logs is only made again when names come or go, and not while it is open. */
    function drawChoice() {
      const text = JSON.stringify([source, page.picked, ...["container", "service"].map((kind) => listOf(page.feed, kind).map((thing) => thing.name))]);
      if (text === choices || choice.contains(document.activeElement)) return;
      choices = text;
      const select = logChoice(page.feed, source, page.picked);
      select.addEventListener("change", () => {
        source = select.value;
        update();
      });
      choice.replaceChildren(select);
    }

    function hold(wanted) {
      paused = wanted;
      const words = paused ? "Go on" : "Pause";
      pause.setAttribute("aria-label", words);
      pause.title = words;
      pause.setAttribute("aria-pressed", String(paused));
      pause.replaceChildren(icon(paused ? "play" : "pause"));
      draw();
    }

    function open() {
      const mine = new WebSocket(`wss://${location.host}/api/logs?of=${encodeURIComponent(following)}`);
      socket = mine;
      mine.onmessage = ({ data }) => {
        if (mine !== socket) return;
        const added = JSON.parse(data);
        // A log that only says why it cannot be read is asked for less and less often.
        if (!added.note) tries = 0;
        problem = "";
        if (lines.add(added) && !paused) paper.replaceChildren();
        draw();
      };
      mine.onclose = () => {
        if (mine !== socket) return;
        socket = null;
        // The last lines stay on screen while it tries again.
        lines.restart();
        if (lines.list.at(-1)?.end) {
          ended = stateNow();
          say();
          return;
        }
        problem = "The log ended or was cut off. Trying again.";
        say();
        timer = setTimeout(open, Math.max(2000, waitBefore(tries++)));
      };
    }

    /** Changes when a container starts or stops. */
    function stateNow() {
      const { state, since } = find(page.feed, following) ?? {};
      return `${state} ${since}`;
    }

    function close() {
      ended = null;
      clearTimeout(timer);
      const old = socket;
      socket = null;
      old?.close();
    }

    function row(line) {
      const at = line.at && h("time", { title: moment(line.at) }, clock(line.at, true));
      return h("div", { class: line.note ? "about" : kindOf(line.level) }, at && [at, " "], line.from && [h("em", {}, line.from), " "], h("span", {}, line.text));
    }

    function redraw() {
      paper.replaceChildren();
      drawn = 0;
      draw(true);
    }

    function draw(all = false) {
      if (!paused || all) {
        const atEnd = paper.scrollHeight - paper.scrollTop - paper.clientHeight < 30;
        const news = lines.list.filter((line) => line.id >= drawn);
        drawn = lines.next;
        paper.append(...news.filter((line) => passes(line, level.value, word.value)).map(row));
        while (paper.childElementCount > lines.list.length) paper.firstElementChild.remove();
        if (atEnd || all) paper.scrollTop = paper.scrollHeight;
      }
      say();
    }

    function say() {
      const waiting = paused ? lines.list.filter((line) => line.id >= drawn).length : 0;
      const none = lines.list.length ? "No line fits." : `No lines from ${nameOf(following)} yet.`;
      setText(note, problem || (waiting ? `${waiting} new ${waiting === 1 ? "line" : "lines"}` : paper.childElementCount ? "" : none));
    }

    function update() {
      drawChoice();
      const wanted = follows(source, page.picked);
      if (wanted === following) {
        if (ended === null || ended === stateNow()) return;
        ended = null;
        open();
        return;
      }
      close();
      following = wanted;
      lines.list = [];
      lines.restart();
      tries = 0;
      problem = "";
      paper.setAttribute("aria-label", `Log of ${nameOf(wanted)}`);
      hold(false);
      redraw();
      open();
    }

    return {
      update,
      stop: close,
      get showing() {
        return following;
      },
    };
  },
};
