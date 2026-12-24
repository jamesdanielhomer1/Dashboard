// The sides "Render", "Queue" and "Settings".

import { h } from "/dom.js";
import { button, check, field, mark, select } from "./parts.js";
import { scene, shownRender, state } from "./store.js";
import { byWhom, count, doing, inOrder, isBusy, isOver, left, time, took } from "./words.js";

const ENGINES = [["cycles", "Cycles"], ["eevee", "EEVEE"]];

/** What is chosen for the next render: from the form, or else from the project. */
export function chosenOptions() {
  const now = scene()?.render;
  const { form } = state;
  const engine = form.engine ?? (now?.engine === "eevee" ? "eevee" : "cycles");
  return { engine, width: form.width ?? now?.size[0], height: form.height ?? now?.size[1], scale: form.scale ?? now?.scale, samples: form.samples ?? now?.samples, format: form.format ?? "png", device: form.device ?? "auto", denoise: form.denoise ?? now?.denoise ?? true };
}

const wrong = (name) => (state.wrong?.field === name ? state.wrong.text : null);
const set = (name, more = {}) => ({ "data-change": "form", "data-name": name, ...more });
const number = (name, value, more) => h("input", { class: "input", type: "number", value: value ?? "", ...set(name), ...more });

export function render() {
  const now = scene();
  if (!now) return h("p", { class: "muted" }, "The settings for a render are here once the project is open.");
  const { ability, form } = state;
  const { engine, width, height, scale, samples, format, device, denoise } = chosenOptions();
  const cards = ability.devices.filter((one) => one.kind !== "cpu");
  const which = [["now", `Frame ${state.frame}`], ["all", `All frames, ${now.frames.start} to ${now.frames.end}`], ["some", "Other frames"]];
  const real = [width, height].map((v) => Math.floor((v * scale) / 100));
  const known = wrong("frames") || wrong("size") || wrong("samples") || wrong("scale");
  return [
    field("Frames", select(which, form.which, set("which"))),
    form.which === "some" && field("Which frames", h("input", { class: "input", value: form.frames, placeholder: `${now.frames.start}-${now.frames.end}`, ...set("frames") }), wrong("frames")),
    field("Engine", select(ENGINES, engine, set("engine"))),
    engine === "eevee" && ability.known && !ability.eevee && h("p", { class: "bad" }, "EEVEE does not work on this server. It needs a graphics card, or Mesa to draw without one."),
    engine === "eevee" && /llvmpipe|softpipe|swrast/i.test(ability.eevee ?? "") && h("p", { class: "muted" }, "Without a graphics card EEVEE draws on the processor. Cycles may be quicker."),
    h("div", { class: "bl-pair" }, field("Width", number("width", width, { min: 4 }), wrong("size")), field("Height", number("height", height, { min: 4 })), field("Scale in %", number("scale", scale, { min: 1, max: 100 }), wrong("scale")), field("Samples", number("samples", samples, { min: 1 }), wrong("samples"))),
    scale < 100 && h("p", { class: "muted" }, `The pictures will be ${real[0]} by ${real[1]}.`),
    h("div", { class: "bl-pair" }, field("Files", select([["png", "PNG"], ["jpeg", "JPEG"], ["exr", "OpenEXR"]], format, set("format"))), engine === "cycles" && field("Render on", select([["auto", cards.length ? "Graphics card" : "Processor"], ...(cards.length ? [["cpu", "Processor"]] : [])], device, set("device")))),
    engine === "cycles" && check("Remove noise", denoise, set("denoise")),
    !now.camera && h("p", { class: "bad" }, "The scene has no camera, so it cannot be rendered yet."),
    state.wrong && !known && h("p", { class: "bad", role: "alert" }, state.wrong.text),
    h("div", { class: "bl-buttons" }, button("Render", "render", { class: "button main", disabled: !now.camera || Boolean(ability.problem) }), Object.keys(form).some((key) => !["which", "frames"].includes(key)) && button("As in the project", "form-reset")),
    results(),
  ];
}

/** The renders of this project that have pictures. */
function results() {
  const mine = state.jobs.filter((job) => job.kind === "render" && job.project === state.project && job.pictures);
  if (!mine.length) return null;
  const shown = shownRender();
  return [
    h("h3", {}, "Pictures"),
    h("ul", { class: "bl-list" }, mine.reverse().slice(0, 30).map((job) => h("li", { "data-key": `p${job.id}` }, h("button", { type: "button", class: "bl-row", "data-do": "pictures", "data-id": job.id, "aria-pressed": String(state.mode === "render" && job === shown) }, h("span", {}, `Job ${job.id}, ${count(job.pictures, "picture")}`), h("small", {}, job.options.engine === "eevee" ? "EEVEE" : job.options.engine ? "Cycles" : ""))))),
    h("p", { class: "muted" }, "The files are on the server in ", h("code", {}, `~/blender/renders/${state.project}${shown ? `/${shown.id}` : ""}`)),
  ];
}

// ---------------------------------------------------------------- the queue

function card(job, now) {
  const rest = left(job, now);
  // There are many small changes, and Undo is what one wants to do with them
  const isSmall = ["edit", "new"].includes(job.kind) && job.status === "done";
  const when = job.status === "running" ? [doing(job), rest === null ? `${took(job, now)} so far` : `${time(rest)} left`] : [isOver(job) && job.started && `Took ${took(job, now)}`, job.pictures > 0 && count(job.pictures, "picture")];
  return h(
    "li",
    { class: "bl-job", "data-key": `j${job.id}`, "data-status": job.status },
    h("div", { class: "bl-line" }, h("b", {}, `${job.project}: ${job.words}`), mark(job)),
    h("p", { class: "muted" }, [`Job ${job.id}, ${byWhom(job.by)}`, ...when].filter(Boolean).join(". ")),
    job.status === "running" && job.kind === "render" && h("progress", { max: 100, value: job.percent, "aria-label": `${job.percent}% done` }),
    job.error && h("p", { class: "bad" }, job.error),
    job.status === "asking" && h("p", {}, `${job.by.name} wants to run a script on ${job.project}. Read it first.`),
    !isSmall && h(
      "div",
      { class: "bl-buttons" },
      job.status === "asking" && [button("Read the script", "read", { "data-id": job.id }), button("Allow", "allow", { "data-id": job.id }), button("Decline", "decline", { "data-id": job.id, class: "button danger" })],
      job.pictures > 0 && button("Pictures", "pictures", { "data-id": job.id }),
      (isOver(job) || job.status === "running") && button("Log", "log", { "data-id": job.id }),
      job.kind === "script" && isOver(job) && button("Script", "read", { "data-id": job.id }),
      job.status === "queued" && job.kind === "render" && state.jobs.some((one) => one !== job && one.status === "queued" && one.kind === "render") && button("Do first", "first", { "data-id": job.id }),
      isBusy(job) && button("Cancel", "cancel", { "data-id": job.id, class: "button danger" }),
      isOver(job) && ["render", "script"].includes(job.kind) && button("Again", "again", { "data-id": job.id }),
      isOver(job) && button("Remove", "remove", { "data-id": job.id }),
    ),
  );
}

export function queue(now) {
  const jobs = inOrder(state.jobs);
  return [
    h("div", { class: "bl-buttons", "data-key": "pause" }, check("Pause renders", state.paused, { "data-change": "pause" })),
    state.paused && h("p", { class: "muted" }, "The render that is running goes on to its end. The next one waits."),
    jobs.length ? h("ul", { class: "bl-jobs" }, jobs.slice(0, 100).map((job) => card(job, now))) : h("p", { class: "muted" }, "Nothing has been done yet. Renders, scripts and changes are listed here."),
  ];
}

// ---------------------------------------------------------------- settings

function server() {
  const { ability } = state;
  if (!ability.known) return h("p", { class: "muted" }, "Checking what works on this server");
  const cards = ability.devices.filter((one) => one.kind !== "cpu").map((one) => one.name);
  return [
    ability.problem && h("p", { class: "bad" }, ability.problem),
    h("dl", {}, h("dt", {}, "Blender"), h("dd", {}, ability.version ?? "Not found"), h("dt", {}, "Cycles renders on"), h("dd", {}, ability.version ? cards.join(", ") || "Processor" : "–"), h("dt", {}, "EEVEE"), h("dd", {}, ability.version ? (ability.eevee ?? "Does not work here") : "–")),
  ];
}

function fields() {
  const { limits, scripts, undo } = state.settings.settings;
  const at = (name, more) => ({ "data-change": "setting", "data-name": name, ...more });
  const whole = (name, value, more) => h("input", { class: "input", type: "number", value: value ?? "", ...at(name), ...more });
  return [
    h("h3", {}, "Scripts"),
    check("Scripts can run", scripts.on, at("scripts.on")),
    field("Scripts of agents", select([["ask", "Ask me each time"], ["allow", "Run without asking"], ["off", "Never run"]], scripts.agents, at("scripts.agents"))),
    h("p", { class: "muted" }, "Scripts have no network, and see nothing of the server except your projects folder."),
    h("h3", {}, "Limits"),
    h("div", { class: "bl-pair" }, field("Minutes for a job", whole("limits.minutes", limits.minutes, { min: 1 })), field("Memory in GB", whole("limits.memory_gb", limits.memory_gb, { min: 1, placeholder: "No limit" })), field("Jobs that may wait", whole("limits.waiting", limits.waiting, { min: 1 })), field("Versions to undo", whole("undo", undo, { min: 1 }))),
  ];
}

export function settings() {
  if (!state.settings) return null;
  const { problem, file, text } = state.settings;
  return [
    h("h3", {}, "This server"),
    server(),
    h("div", { class: "bl-buttons" }, button("Check again", "check", { disabled: !state.ability.known })),
    h("div", { class: "bl-line bl-over" }, h("code", {}, file), button(state.asText ? "Fields" : "YAML", "as-text")),
    problem && h("p", { class: "bad" }, `${problem} The settings before it are in use.`),
    state.wrong?.field === "settings" && h("p", { class: "bad", role: "alert" }, state.wrong.text),
    state.asText ? [h("textarea", { class: "input bl-yaml", rows: "18", spellcheck: "false", autocapitalize: "off", "aria-label": "Settings as YAML", "data-input": "yaml" }, state.draft ?? text), h("div", { class: "bl-buttons" }, button("Save", "save-text", { class: "button main" }))] : fields(),
  ];
}
