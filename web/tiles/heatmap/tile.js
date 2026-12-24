// The average of one metric on each day of the last year. Setting: metric.

import { api } from "../../api.js";
import { h, setText } from "../../dom.js";
import { join, metric } from "../../format.js";
import { METRICS } from "../../settings.js";
import { fitting, inWords, shade, today, weekday, yearOf } from "./year.js";

const ASK_EVERY = 15 * 60_000;
/** Room for the names of the days at the left, and for the months and the words below. */
const [LEFT, AROUND] = [36, 48];

export default {
  title: ({ metric: name }) => `${METRICS[name].line ?? METRICS[name].name} by day`,
  least: [270, 175, 260],
  metrics: ({ metric: name }) => [name],

  create(body, { metric: name }) {
    let points = null;
    let asked = -Infinity;
    let stopped = false;
    let shown = "";
    const words = (value) => join(metric(name, value));
    const squares = h("div", { class: "year", role: "img" });
    const sum = h("span");
    const key = h("span", { class: "shades" });
    const foot = h("div", { class: "year-foot muted" }, sum, key);
    const note = h("p", { class: "note", role: "status" });
    const box = h("div", { class: "year-box" }, squares, foot);
    body.append(box, note);
    const resized = new ResizeObserver(() => draw());
    resized.observe(body);

    async function load() {
      asked = performance.now();
      try {
        const answer = await api("GET", `days?name=${name}&ahead=${today().ahead}`);
        if (stopped) return;
        points = answer.points;
        setText(note, "");
      } catch (error) {
        if (stopped) return;
        setText(note, `${error.message} ${error.hint ?? ""}`);
      }
      draw();
    }

    function draw() {
      if (!points) return;
      const edge = getComputedStyle(body);
      const width = box.clientWidth - LEFT;
      if (width < 40) return;
      const { size, gap, weeks } = fitting(width, body.clientHeight - parseFloat(edge.paddingTop) - parseFloat(edge.paddingBottom) - AROUND);
      const last = today().day;
      const text = JSON.stringify([points, size, weeks, last]);
      if (text === shown) return;
      shown = text;
      // The words and colours are about the whole year, however much of it fits.
      const { days, limits, average, highest } = yearOf(points, last);
      const some = days.slice((53 - weeks) * 7);
      box.style.setProperty("--square", `${size}px`);
      box.style.setProperty("--gap", `${gap}px`);
      box.style.setProperty("--year", `${weeks * size + LEFT}px`);
      const place = (el, row, column) => {
        el.style.gridArea = `${row} / ${column}`;
        return el;
      };
      const months = [];
      let before = -9;
      for (let week = 0; week < weeks - 1; week++) {
        const month = (at) => some[at * 7] && inWords(some[at * 7][0], { month: "short" });
        if (week - before <= 2 || (week && month(week) === month(week - 1))) continue;
        // A month that is nearly over has no room for its name.
        if (week === 0 && month(2) !== month(0)) continue;
        months.push(place(h("u", {}, month(week)), 1, week + 2));
        before = week;
      }
      const names = [["Mon", 3], ["Wed", 5], ["Fri", 7]].map(([day, row]) => place(h("b", {}, day), row, 1));
      squares.replaceChildren(
        ...months,
        ...names,
        ...some.map(([day, value], i) => {
          const when = inWords(day, { weekday: "short", day: "numeric", month: "short", year: "numeric" });
          return place(h("i", { "data-shade": shade(value, limits), title: `${when}: ${value === null ? "no readings" : words(value)}` }), weekday(day) + 2, Math.floor(i / 7) + 2);
        }),
      );
      const about = highest ? `Average ${words(average)}, highest ${words(highest[1])} on ${inWords(highest[0], { day: "numeric", month: "short" })}` : "The first day is on its way.";
      setText(sum, about);
      squares.setAttribute("aria-label", `${METRICS[name].name} by day. ${about}`);
      const meanings = ["No readings", ...(limits.length ? [`Below ${words(limits[0])}`, `${words(limits[0])} to ${words(limits[1])}`, `${words(limits[1])} to ${words(limits[2])}`, `${words(limits[2])} and above`] : [])];
      key.replaceChildren("Less", ...meanings.map((title, i) => h("i", { "data-shade": i, title })), "More");
    }

    return {
      update() {
        if (performance.now() - asked > ASK_EVERY) load();
      },
      stop() {
        stopped = true;
        resized.disconnect();
      },
    };
  },
};
