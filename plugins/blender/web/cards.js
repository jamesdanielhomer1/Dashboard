// The four figures at the top.

import { h } from "/dom.js";
import { running, scene, shownRender, state } from "./store.js";
import { count, isOver, left, time, took } from "./words.js";

function card(title, figure, what, detail, part, scale) {
  return h(
    "section",
    { class: "bl-card", "aria-label": title },
    h("h2", {}, title),
    h("strong", {}, figure),
    h("span", { class: "bl-what" }, what),
    h("span", { class: "bl-detail" }, detail),
    h("progress", { max: 1, value: part, "aria-hidden": "true" }),
    h("span", { class: "bl-scale" }, scale.map((text) => h("small", {}, text))),
  );
}

function jobCard(now) {
  const job = running();
  if (!job) return card("Job", "–", "Nothing runs", state.paused ? "Renders are paused" : "", 0, []);
  const rest = left(job, now);
  const isRender = job.kind === "render";
  return card("Job", isRender ? `${job.percent}%` : "…", `Job ${job.id}, ${job.project}`, isRender && rest !== null ? `${time(rest)} left` : `${took(job, now)} so far`, isRender ? job.percent / 100 : 0, isRender ? ["0", "50", "100"] : [job.words]);
}

function queueCard() {
  const of = (status) => state.jobs.filter((job) => job.status === status).length;
  const over = state.jobs.filter(isOver).length;
  const asking = of("asking");
  return card("Queue", String(of("queued")), "Waiting", asking ? `${asking} need${asking === 1 ? "s" : ""} you` : `${of("failed")} failed`, state.jobs.length ? over / state.jobs.length : 0, [`${of("done")} finished`, `${state.jobs.length} in all`]);
}

function sceneCard() {
  const now = scene();
  if (!now) return card("Scene", "–", "Objects", "", 0, []);
  const hidden = now.objects.filter((object) => (state.drafts.get(object.name)?.hidden ?? object.hidden) === true).length;
  const shown = now.objects.length - hidden;
  return card("Scene", String(now.count), "Objects", count(Object.keys(now.materials).length, "material"), now.objects.length ? shown / now.objects.length : 0, [`${shown} shown`, `${hidden} hidden`]);
}

function frameCard() {
  const now = scene();
  if (!now) return card("Frame", "–", "", "", 0, []);
  const { start, end, rate } = now.frames;
  const middle = Math.round((start + end) / 2);
  const at = state.mode === "render" && shownRender() && state.picture ? state.picture.frame : state.frame;
  return card("Frame", String(at), `of ${end}`, `${Math.round(rate * 100) / 100} a second`, end > start ? Math.max(0, Math.min(1, (at - start) / (end - start))) : 1, end - start > 1 ? [String(start), String(middle), String(end)] : [String(start), String(end)]);
}

export const cards = (now) => [jobCard(now), queueCard(), sceneCard(), frameCard()];
