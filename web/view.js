// How the page is laid out on this device: by the room there is, always as tiles, as on a phone,
// or as a display on the wall. The wall display can go from one dashboard to the next.

import { h, toast } from "./dom.js";
import { openMenu } from "./menu.js";
import { ROTATE_EVERY } from "./settings.js";

const VIEWS = { auto: ["Automatic", "grid"], tiles: ["Tiles", "right"], phone: ["Phone preview", "list"], wall: ["Wall display", "screen"] };
const page = document.documentElement;

export const viewOf = () => page.dataset.view ?? "auto";

/**
 * `shell` is the element around everything. `changed()` runs after a switch, and `next()` shows the
 * next dashboard. `minutes` is how long someone stays signed in without doing anything. Returns { menu(button), stop() }.
 */
export function createView(shell, changed, next, minutes) {
  let timer;
  const rotate = h("input", { type: "checkbox", id: "rotate", onchange: turn });
  const bar = h("div", { class: "wallbar" }, h("label", { class: "check", for: "rotate" }, "Go through the dashboards", rotate), h("button", { class: "button", onclick: () => use("auto") }, "Leave the wall display"));

  function turn() {
    clearInterval(timer);
    if (viewOf() === "wall" && rotate.checked) timer = setInterval(next, ROTATE_EVERY);
  }

  function use(view) {
    page.dataset.view = view;
    localStorage.setItem("view", view);
    if (view === "wall") shell.append(bar);
    else bar.remove();
    turn();
    dispatchEvent(new Event("themechange"));
    changed(view);
  }

  function escape(event) {
    if (event.key === "Escape" && viewOf() === "wall" && !document.querySelector("dialog[open]")) use("auto");
  }

  const saved = localStorage.getItem("view");
  if (Object.hasOwn(VIEWS, saved) && saved !== "auto") use(saved);
  addEventListener("keydown", escape);
  return {
    menu(button) {
      openMenu(button, Object.entries(VIEWS).map(([view, [name, icon]]) => ({ name, icon, about: view === "wall" && `Signs out after ${minutes} minutes without use`, on: view === viewOf(), run: () => choose(view) })), { name: "View" });
    },
    choose,
    /** Each view with its name. */
    names: Object.entries(VIEWS).map(([view, [name]]) => [view, name]),
    stop() {
      clearInterval(timer);
      removeEventListener("keydown", escape);
      delete page.dataset.view;
    },
  };

  function choose(view) {
    use(view);
    if (view === "wall") toast("Press Escape to leave the wall display.");
  }
}
