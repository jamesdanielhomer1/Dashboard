// Below the view: the script, the log, and commands.

import { h } from "/dom.js";
import { button, mark, select } from "./parts.js";
import { isChanging, jobOf, state } from "./store.js";

/** Scripts to start from. They are only text until someone runs them. */
const STARTS = {
  "Ring of cubes": `import math

import bpy

# Cubes on a circle, each one turned to face the middle
count, radius = 16, 5
for i in range(count):
    angle = i / count * math.tau
    bpy.ops.mesh.primitive_cube_add(
        size=1,
        location=(math.cos(angle) * radius, math.sin(angle) * radius, 0.5),
        rotation=(0, 0, angle),
    )
    bpy.context.object.name = f"Ring.{i + 1:03}"
`,
  "Turn the chosen object": `import math

import bpy

# One full turn over all frames, at an even speed
scene = bpy.context.scene
thing = bpy.data.objects["CHOSEN"]
thing.rotation_mode = "XYZ"
start = thing.rotation_euler.z
for frame, angle in [(scene.frame_start, start), (scene.frame_end + 1, start + math.tau)]:
    thing.rotation_euler.z = angle
    thing.keyframe_insert("rotation_euler", index=2, frame=frame)
`,
  "List what is in the project": `import bpy

for thing in bpy.data.objects:
    print(thing.type, thing.name, tuple(round(v, 2) for v in thing.location))
`,
};

const numbers = h("div", { class: "numbers", "aria-hidden": "true" });
export const code = h("textarea", { class: "code", spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off", "aria-label": "Python script", oninput: () => count(), onscroll: () => (numbers.scrollTop = code.scrollTop) });
code.value = STARTS["Ring of cubes"];
const paper = h("div", { class: "paper bl-paper" }, numbers, code);

export const log = h("pre", { class: "bl-log", tabindex: "0", "aria-label": "Log" });
export const said = h("div", { class: "bl-said", role: "log", "aria-label": "Answers", tabindex: "0" });
export const command = h("textarea", { class: "input bl-command", rows: "1", spellcheck: "false", autocapitalize: "off", autocomplete: "off", "aria-label": "Command", placeholder: "help" });
const row = h("div", { class: "bl-buttons" });
const about = h("div", { class: "bl-buttons" });

export const panes = {
  script: h("div", { class: "bl-pane" }, row, paper),
  log: h("div", { class: "bl-pane" }, about, log),
  commands: h("div", { class: "bl-pane" }, said, command, h("div", { class: "bl-buttons" }, button("Run", "command", { class: "button main" }), button("All commands", "help"), h("span", { class: "muted" }, "Agents on this server use the same ones: ", h("code", {}, 'mainlib-blender do "state" --as NAME')))),
};

let counted = "";
/** The numbers beside the lines, and the line with the mistake. */
function count() {
  const lines = code.value.split("\n").length;
  const bad = state.mistake?.line ?? 0;
  const key = `${lines}/${bad}`;
  if (key === counted) return;
  counted = key;
  numbers.replaceChildren(...Array.from({ length: lines }, (_, i) => h("span", { class: i + 1 === bad ? "bad" : "" }, String(i + 1))));
}

export function start(name) {
  const text = STARTS[name];
  if (!text) return;
  code.value = text.replace("CHOSEN", (state.chosen ?? "Cube").replaceAll("\\", "\\\\").replaceAll('"', '\\"'));
  state.mistake = null;
  count();
}

/** Puts a script in the editor, such as one that an agent wants to run. */
export function put(text) {
  code.value = text;
  state.mistake = null;
  code.scrollTop = 0;
  count();
}

export function draw(patch) {
  const { settings, mistake } = state;
  const off = settings && !settings.settings.scripts.on;
  const job = mistake && jobOf(mistake.id);
  patch(row,
    select([["", "Start from"], ...Object.keys(STARTS).map((name) => [name, name])], "", { "data-change": "start", "aria-label": "Start from a script" }),
    button("Run on scene", "run", { class: "button main", title: "Ctrl+Enter", disabled: off || !state.project || Boolean(state.ability.problem) }),
    off ? h("span", { class: "muted" }, "Scripts are turned off in the settings.") : job ? h("span", { class: "bl-line" }, mark(job), job.error ? h("span", { class: "bad" }, job.error) : null, button("Log", "log", { "data-id": job.id })) : h("span", { class: "muted" }, isChanging() ? "" : "It changes the project. Undo brings the version before back."));
  count();

  const shown = state.log && jobOf(state.log.id);
  const jobs = [...state.jobs].reverse().slice(0, 50).map((one) => [String(one.id), `Job ${one.id}, ${one.project}: ${one.words}`]);
  patch(about, jobs.length ? select(jobs, String(state.log?.id ?? jobs[0][0]), { "data-change": "log", "aria-label": "Log of" }) : h("p", { class: "muted" }, "There is no log yet."), shown ? mark(shown) : null);
  const text = state.log?.text ?? "";
  if (log.textContent !== text) {
    const follow = log.scrollHeight - log.scrollTop - log.clientHeight < 60;
    log.textContent = text;
    if (follow) log.scrollTop = log.scrollHeight;
  }
  log.hidden = !text;

  while (said.children.length > state.said.length) said.lastChild.remove();
  for (const { text: asked, answer, bad } of state.said.slice(said.children.length)) said.append(h("div", {}, h("b", {}, asked), h("pre", { class: bad ? "bad" : "" }, answer)));
  said.hidden = !state.said.length;
}
