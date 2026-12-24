// Any tile that a plugin fills. The plugin's program sends what to show; this draws it. The
// fields are listed in docs/PLUGINS.md, and one that is missing is left out.

import { api } from "../../api.js";
import { h, stateMark } from "../../dom.js";
import { pluginOf } from "../../plugins.js";

export const STATES = { queued: "Waiting", running: "Running", blocked: "Needs you", done: "Done", failed: "Failed", cancelled: "Cancelled" };

const isText = (value) => typeof value === "string" && value !== "";
const stateOf = (value) => (Object.hasOwn(STATES, value) ? value : null);

/** Takes only what makes sense from an answer. */
export function clean(data) {
  const tasks = Array.isArray(data.tasks) ? data.tasks : [];
  return {
    status: stateOf(data.status),
    title: isText(data.title) ? data.title : "",
    text: isText(data.text) ? data.text : "",
    progress: Number.isFinite(data.progress) ? Math.min(100, Math.max(0, data.progress)) : null,
    tasks: tasks
      .filter((task) => isText(task?.title))
      .slice(0, 50)
      .map((task) => ({ title: task.title, text: isText(task.text) ? task.text : "", status: stateOf(task.status), open: isText(task.open) ? task.open : "" })),
    open: isText(data.open) ? data.open : "",
  };
}

const kindOf = (settings) => pluginOf(settings.type)?.tiles.find((t) => t.type === settings.type.split("/")[1]);

export default {
  title: (settings) => kindOf(settings)?.name ?? settings.type,
  least: [250, 170],
  metrics: () => [],

  create(body, settings, page) {
    const [id, tile] = settings.type.split("/");
    const plugin = pluginOf(settings.type);
    if (!kindOf(settings)) {
      const words = !plugin ? "is not on this server" : !plugin.on ? "is switched off" : !plugin.yours ? "is not for you" : "does not fill this tile";
      body.append(h("p", { class: "muted" }, `This tile belongs to the plugin ${plugin?.name ?? id}, which ${words}.`));
      return { update() {} };
    }
    let problem = "";
    let drawn = "";
    let stopped = false;

    function draw(data) {
      const now = JSON.stringify(data);
      if (now === drawn) return;
      drawn = now;
      const link = (words, open) => (plugin.tab && page.openPlugin ? h("button", { class: "link", onclick: () => page.openPlugin(id, open) }, words) : words);
      const state = (status) => status && h("span", { class: `state ${status}` }, stateMark(status), STATES[status]);
      const bar = data.progress !== null && h("progress", { max: "100", value: String(data.progress), "aria-label": "Progress" });
      body.replaceChildren(
        ...[
          (data.status || data.title) && h("p", { class: "head" }, data.title && h("b", {}, link(data.title, data.open)), state(data.status)),
          data.text && h("p", {}, data.text),
          bar,
          data.tasks.length > 0 && h("ul", { class: "tasks" }, data.tasks.map((t) => h("li", {}, h("span", {}, t.open ? link(t.title, t.open) : t.title), state(t.status), t.text && h("small", { class: "muted" }, t.text)))),
        ].filter(Boolean),
      );
    }

    async function load() {
      if (document.hidden) return;
      try {
        const answer = await api("POST", `plugins/${id}/tile`, { tile, settings });
        if (stopped) return;
        problem = "";
        draw(clean(answer));
      } catch (error) {
        if (!stopped) problem = `${error.message} ${error.hint}`;
      }
    }
    load();
    const timer = setInterval(load, kindOf(settings).every * 1000);
    return {
      update: () => ({ problem }),
      stop() {
        stopped = true;
        clearInterval(timer);
      },
    };
  },
};
