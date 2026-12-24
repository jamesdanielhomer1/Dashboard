// The side "Objects": the list, and everything about the chosen one.

import { h } from "/dom.js";
import { sign } from "./signs.js";
import { withDraft } from "./model.js";
import { object, scene, state } from "./store.js";
import { button, field, select } from "./parts.js";
import { count, toHex } from "./words.js";

/** More rows than this make the page slow. The field Find reaches the others. */
const ROWS = 300;
const SHAPES = [["", "Add object"], ["cube", "Cube"], ["sphere", "Sphere"], ["cylinder", "Cylinder"], ["cone", "Cone"], ["torus", "Torus"], ["plane", "Plane"], ["point", "Point light"], ["sun", "Sun"], ["area", "Area light"], ["camera", "Camera"]];

function row(one) {
  const { hidden } = withDraft(one, state.drafts);
  const active = one.name === scene().camera;
  return h(
    "li",
    { "data-key": one.name, class: hidden ? "bl-hidden" : "" },
    h("button", { type: "button", class: "bl-row", "data-do": "select", "data-name": one.name, "aria-pressed": String(one.name === state.chosen) }, sign(one.light?.kind === "sun" ? "sun" : one.type), h("span", {}, one.name), active && scene().objects.filter((o) => o.type === "camera").length > 1 ? h("small", {}, "renders") : null),
    h("button", { type: "button", class: "bl-quiet", "data-do": "hide", "data-name": one.name, disabled: one.linked, "aria-pressed": String(!hidden), "aria-label": `${hidden ? "Show" : "Hide"} ${one.name}`, title: hidden ? "Show" : "Hide" }, sign(hidden ? "closed" : "eye")),
  );
}

const number = (name, value, more = {}) => h("input", { class: "input", type: "number", step: "any", value: String(value), "data-change": "value", "data-name": name, "data-of": state.chosen, ...more });

const three = (label, name, values, unit) =>
  h("fieldset", { class: "bl-three" }, h("legend", {}, label), ["X", "Y", "Z"].map((axis, i) => number(name, values[i], { "data-at": i, "aria-label": `${label} ${axis}`, title: unit ? `${axis}, ${unit}` : axis })));

function materialOf(one) {
  const { materials } = scene();
  if (one.type !== "mesh") return null;
  const about = one.material && { ...materials[one.material], ...state.drafts.get(one.name) };
  const list = [["", "No material"], ...Object.keys(materials).sort().map((name) => [name, name])];
  return [
    h("h3", {}, "Material"),
    field("Name", select(list, one.material ?? "", { "data-change": "material", "data-of": one.name })),
    about?.fixed && h("p", { class: "muted" }, "Its colour comes from a picture or from other parts, so a script or Blender itself has to change it."),
    h("div", { class: "bl-pair" },
      field("Colour", h("input", { type: "color", value: toHex(about?.color ?? [0.8, 0.8, 0.8]), "data-change": "color", "data-of": one.name, disabled: about?.fixed })),
      about && field("Metallic", number("metallic", about.metallic, { min: 0, max: 1 })),
      about && field("Roughness", number("roughness", about.roughness, { min: 0, max: 1 })),
      about && field("Glow", number("glow", about.glow, { min: 0 }))),
  ];
}

function about(one) {
  if (one.linked) return h("p", { class: "muted" }, `${one.name} comes from another file and can only be changed there.`);
  const camera = one.type === "camera";
  return [
    field("Name", h("input", { class: "input", value: one.name, maxlength: "255", "data-change": "rename", "data-of": one.name, autocomplete: "off" })),
    three("Location", "location", one.location),
    three("Rotation", "rotation", one.rotation, "degrees"),
    camera ? null : three("Scale", "scale", one.scale),
    one.light && h("div", { class: "bl-pair" }, field("Power", number("power", one.power ?? one.light.power, { min: 0 })), field("Colour", h("input", { type: "color", value: toHex(one.color ?? one.light.color), "data-change": "color", "data-of": one.name }))),
    camera && [field("Lens in mm", number("lens", one.lens ?? one.camera.lens, { min: 1 })), one.name !== scene().camera && button("Render from this camera", "use-camera")],
    materialOf(one),
    h("h3", {}, "Animation"),
    h("p", { class: "muted" }, one.keys.length ? `Keys at frame ${one.keys.slice(0, 12).join(", ")}${one.keys.length > 12 ? " and more" : ""}` : "No keys. A key keeps the place, rotation and scale at a frame."),
    h("div", { class: "bl-buttons" }, button(`Key at frame ${state.frame}`, "key"), one.keys.length ? button("Clear keys", "clear-keys") : null),
    h("div", { class: "bl-buttons bl-last" }, button("Duplicate", "duplicate"), button("Delete", "delete", { class: "button danger" })),
  ];
}

export function objects() {
  const now = scene();
  if (!now) return h("p", { class: "muted" }, "The objects of the project are listed here once it is open.");
  const wanted = state.find.trim().toLowerCase();
  const found = now.objects.filter((one) => one.name.toLowerCase().includes(wanted));
  const one = object();
  return [
    h("div", { class: "bl-buttons", "data-key": "add" }, select(SHAPES, "", { "data-change": "add", "aria-label": "Add an object" }), h("input", { class: "input", type: "search", value: state.find, "data-input": "find", placeholder: "Find", "aria-label": "Find an object", autocomplete: "off" })),
    h("ul", { class: "bl-list", "data-key": "list" }, found.slice(0, ROWS).map(row)),
    !found.length && h("p", { class: "muted" }, wanted ? "Nothing has that name." : "The scene is empty."),
    found.length > ROWS && h("p", { class: "muted" }, `And ${count(found.length - ROWS, "more", "more")}. Use Find to reach them.`),
    now.count > now.objects.length && h("p", { class: "muted" }, `The page lists the first ${now.objects.length} of ${now.count} objects.`),
    one ? h("div", { class: "bl-about", "data-key": `about ${one.name}` }, about(withDraft(one, state.drafts))) : found.length > 0 && h("p", { class: "muted" }, "Select an object in the list or click it in the view."),
  ];
}
