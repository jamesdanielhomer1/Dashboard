// Metrics over time. Settings: metrics, history, min, max.

import { api } from "../../api.js";
import { cursor } from "../../cursor.js";
import { h, setText } from "../../dom.js";
import { clock, dayOf, join, metric, moment } from "../../format.js";
import { eventsSince } from "../../happened.js";
import { draw, nearest, niceTop, timeAt } from "../../plot.js";
import { BY_THE_MINUTE, HISTORY, KEPT_HERE, METRICS } from "../../settings.js";

const COLOURS = ["--line1", "--line2", "--line3"];
const MINUTE = 60_000;

/** Percentages and degrees share a scale up to 100. Everything else has its own. */
const kindOf = (name) => ({ "%": "share", "°C": "share" })[METRICS[name].unit] ?? METRICS[name].unit;

export default {
  title: ({ metrics }) => metrics.map((name) => METRICS[name].name).join(", "),
  least: [270, 215],
  metrics: ({ metrics }) => metrics,

  create(body, { metrics, history = "15 min", min, max }, { feed }) {
    let left = 0; // where the lines start on the canvas
    const names = metrics.filter((name) => feed.source(name).state !== "absent");
    let length = HISTORY[history];
    /** Older points from the server, by metric, and when they were asked for. */
    let older = {};
    let asked = -Infinity;
    let problem = "";
    let stopped = false;

    const values = names.map(() => h("b"));
    const kind = kindOf(names[0]);
    // Lines of another kind get a scale of their own, so the numbers beside the plot are not theirs.
    const mixed = names.some((name) => kindOf(name) !== kind);
    const legend = names.map((name, i) =>
      h("span", {}, h("i", { class: `key${i + 1}` }), METRICS[name].line ?? METRICS[name].name, " ", values[i], mixed && i === 0 ? " (scale)" : ""),
    );
    const when = h("span");
    const choice = h(
      "select",
      { "aria-label": "Length of history", onchange: () => choose(choice.value) },
      Object.keys(HISTORY).map((name) => h("option", { selected: name === history }, name)),
    );
    const canvas = h("canvas", { tabindex: "0", role: "img" });
    const note = h("p", { class: "note", role: "status" });
    const plot = h("div", { class: "plot" }, canvas, note);
    body.append(h("div", { class: "bar" }, h("div", { class: "legend" }, legend, when), choice), plot);

    canvas.addEventListener("pointermove", (event) => {
      const [from, to] = span();
      point(timeAt(event.offsetX, canvas.clientWidth, from, to, left));
    });
    canvas.addEventListener("pointerleave", () => point(null));
    canvas.addEventListener("blur", () => point(null));
    canvas.addEventListener("keydown", (event) => {
      const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
      if (!step) return;
      event.preventDefault();
      const [from, to] = span();
      point(Math.max(from, Math.min(to, (cursor.at ?? to) + (step * length) / 60)));
    });
    const resized = new ResizeObserver(() => paint());
    resized.observe(plot);

    /** What the chart covers. Before the first reading, this device's own clock has to do. */
    function span() {
      const to = feed.serverNow(performance.now()) ?? Date.now();
      return [to - length, to];
    }

    const point = (at) => cursor.point(at);
    const unfollow = cursor.follow(() => paint());

    function choose(name) {
      length = HISTORY[name];
      older = {};
      asked = -Infinity;
      problem = "";
      update();
    }

    /** Asks the server for history the page does not have: once a minute, or less often if it is long. */
    async function load() {
      if (length <= KEPT_HERE || performance.now() - asked < (length > BY_THE_MINUTE ? 10 : 1) * MINUTE) return;
      asked = performance.now();
      const wanted = length;
      const [from, to] = span();
      try {
        const answers = await Promise.all(
          names.map((name) =>
            api("GET", `metrics?name=${name}&from=${Math.floor(from)}&to=${Math.ceil(to)}`),
          ),
        );
        if (stopped || wanted !== length) return;
        older = Object.fromEntries(names.map((name, i) => [name, answers[i].points]));
        problem = "";
      } catch (error) {
        if (stopped || wanted !== length) return;
        problem = `${error.message} ${error.hint}`;
      }
      paint();
    }

    function pointsOf(name, from) {
      const here = feed.points(name, from);
      const start = here[0]?.[0] ?? Infinity;
      return [...(older[name] ?? []).filter(([at]) => at >= from && at < start), ...here];
    }

    function paint() {
      const [from, to] = span();
      // Lines may stop for three intervals: seconds for readings, minutes or quarters for averages.
      const gap = length > BY_THE_MINUTE ? 45 * MINUTE : length > KEPT_HERE ? 3 * MINUTE : 8_000;
      const style = getComputedStyle(body);
      const colour = (name) => style.getPropertyValue(name).trim();
      const series = names.map((name, i) => ({ colour: colour(COLOURS[i]), points: pointsOf(name, from) }));
      const topOf = (wanted) => {
        if (wanted === "share") return 100;
        const highest = Math.max(0, ...series.flatMap((s, i) => (kindOf(names[i]) === wanted ? s.points.map((p) => p[1] ?? 0) : [])));
        return niceTop(Math.max(wanted === "B/s" ? 1000 : 1, highest * 1.05));
      };
      const rates = kind === "B/s";
      const bottom = min ?? 0;
      // The end of the scale has to be above its start, whatever the file says.
      const usual = topOf(kind);
      const top = max > bottom ? max : usual > bottom ? usual : bottom + 1;
      const lines = series.map(({ colour, points }, i) => {
        if (kindOf(names[i]) === kind) return { colour, points };
        const own = topOf(kindOf(names[i]));
        return { colour, points: points.map(([at, value]) => [at, value === null ? null : bottom + (value / own) * (top - bottom)]) };
      });
      const events = eventsSince(feed, from);
      left = draw(canvas, {
        series: lines,
        from,
        to,
        top,
        bottom,
        gap,
        cursor: cursor.at,
        events,
        label: (value) => (rates ? metric(names[0], value).join(" ").replace("/s", "").replace(".00", "").replace(".0", "") : String(value)),
        time: (at) => (length > BY_THE_MINUTE ? dayOf(at) : clock(at, length <= 5 * MINUTE)),
        colours: { line: colour("--line"), muted: colour("--muted"), text: colour("--text"), card: colour("--card"), levels: { ok: colour("--ok"), warning: colour("--warning"), critical: colour("--critical") }, font: style.fontFamily },
      });
      const shown = names.map((name, i) => {
        const value = cursor.at === null ? feed.value(name) : nearest(series[i].points, cursor.at, gap)?.[1];
        const text = join(metric(name, value));
        setText(values[i], text);
        return `${METRICS[name].name} ${text}`;
      });
      const then = cursor.at === null ? "" : length > BY_THE_MINUTE ? moment(cursor.at) : clock(cursor.at, true);
      setText(when, then);
      const near = cursor.at === null ? null : events.findLast(({ at }) => Math.abs(at - cursor.at) < length / 60);
      canvas.setAttribute("aria-label", `Chart, ${then ? `at ${then}` : "now"}: ${shown.join(", ")}. ${near ? `${near.text}. ` : ""}Arrow keys move through time.`);
      const empty = series.every((s) => s.points.length < 2);
      setText(note, problem || (empty ? "The first readings are on their way." : ""));
    }

    function update() {
      load();
      if (cursor.at === null) paint();
    }

    return {
      update,
      stop() {
        stopped = true;
        unfollow();
        // The pointer may have been here, and cannot leave any more.
        cursor.point(null);
        resized.disconnect();
      },
    };
  },
};
