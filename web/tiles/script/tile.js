// What a script of the person says, run again and again. Lines such as "Load=0.4" become
// figures. Settings: script, and every, in seconds. A script that came from elsewhere is shown
// first, and runs once the person approved it.

import { api, SCRIPT_PATIENCE } from "../../api.js";
import { h, icon } from "../../dom.js";

const USUAL_EVERY = 10;

/** Splits what a script said into figures and the rest. */
export function readOutput(text) {
  const [figures, rest] = [[], []];
  for (const line of text.split("\n")) {
    const pair = /^([^=]{1,40})=(.*)$/.exec(line);
    if (pair) figures.push([pair[1].trim(), pair[2].trim()]);
    else if (line.trim()) rest.push(line);
  }
  return { figures, rest: rest.join("\n") };
}

export const APPROVED = "script-approved";

/** Lets { script } or { url } run as this person from now on. Tiles that wait for it go on. */
export async function approve(what) {
  await api("POST", "scripts/approve", what);
  document.dispatchEvent(new CustomEvent(APPROVED, { detail: what.script }));
}

export default {
  title: () => "Custom script",
  least: [230, 130, 260],
  metrics: () => [],

  create(body, { script, every = USUAL_EVERY }, page) {
    let asked = -Infinity;
    let busy = false;
    let stopped = false;
    const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });

    function held() {
      body.replaceChildren(
        h("p", {}, h("b", {}, "You have not approved this script yet."), " It would run with your rights. Read it first."),
        h("pre", { class: "held", tabindex: "0", "aria-label": "The script" }, script),
        h("div", { class: "acts" }, h("button", { class: "button main", onclick: () => approve({ script }).catch(fail) }, "Approve and run")),
      );
    }

    function show({ at, ran, problem }) {
      const { figures, rest } = readOutput(ran?.text ?? "");
      const wrong = problem ?? (ran.code === 0 ? "" : `It ended with error ${ran.code ?? "unknown"}. ${ran.errors.trim()}`);
      const again = body.contains(document.activeElement) && document.activeElement.matches(".again");
      const button = h("button", { class: "tool again", "aria-label": "Run now", title: "Run now", onclick: () => run(true) }, icon("restart"));
      body.replaceChildren(
        ...[
          figures.length && h("div", { class: "figs" }, figures.map(([name, value]) => h("div", {}, h("strong", {}, value), h("small", { class: "muted" }, name)))),
          rest && h("pre", {}, rest),
          wrong && h("p", { class: "bad" }, wrong),
          h("p", { class: "muted ran" }, `Ran ${clock.format(at)}, every ${every} s`, button),
        ].filter(Boolean),
      );
      if (again) button.focus();
    }

    const fail = (error) => stopped || body.replaceChildren(h("p", { class: "note", role: "status" }, `${error.message} ${error.hint ?? ""}`));

    async function run(now = false) {
      if (busy) return;
      busy = true;
      asked = performance.now();
      try {
        const answer = await api("POST", "scripts", { script, every: now ? 0 : every }, SCRIPT_PATIENCE);
        if (stopped) return;
        if (answer.held) {
          held();
          // Someone may approve it on another device.
          asked = performance.now() + 60_000;
        } else show(answer);
      } catch (error) {
        fail(error);
      } finally {
        busy = false;
      }
    }

    const goOn = ({ detail }) => detail === script && run(true);
    document.addEventListener(APPROVED, goOn);
    return {
      update() {
        if (document.hidden || performance.now() - asked < every * 1000) return;
        run();
      },
      stop() {
        stopped = true;
        document.removeEventListener(APPROVED, goOn);
      },
    };
  },
};
