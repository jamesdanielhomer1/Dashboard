// The services a person uses, each with a link to its web page. No settings: the list comes
// from the containers and from services.yaml on the server.

import { h } from "../../dom.js";
import { emptyWords } from "../../table.js";
import { addressOf, launcherOf, levelOf, outside, pageLink } from "../../things.js";

const FILE = "/etc/mainlib/services.yaml";

/** One or two letters to know it by. */
export const lettersOf = ({ icon, name }) => icon ?? name.slice(0, 2);

function row(item, page) {
  const { name, about, state, why, kind, of, pages } = item;
  const working = !["stopped", "failed", "missing", "finished", "paused"].includes(state) || !kind;
  const links = pages.map((one) => ({ ...one, address: addressOf(one) }));
  const main = working && links.find((one) => one.address);
  const words = h("span", {}, h("b", {}, name), about && h("small", { class: "muted" }, about));
  const face = [h("span", { class: "letters", "aria-hidden": "true" }, lettersOf(item)), words];
  const time = main?.ms !== undefined && main?.ms !== null && levelOf(state) === "ok" ? `${main.ms} ms` : state;
  const pick = kind && `${kind}:${of}`;
  const more = working ? links.filter((one) => one !== main) : [];
  return h(
    "li",
    { class: pick && page.picked === pick ? "picked" : "" },
    main ? pageLink(main.address, { class: "face", title: `Open ${main.address}` }, face, outside()) : h("div", { class: "face" }, face),
    pick
      ? h("button", { class: "pick state", "data-level": levelOf(state), "aria-label": `${name}: ${state}. Show details`, title: "Show details and log", onclick: () => page.pick(pick) }, time)
      : h("span", { class: "state", "data-level": levelOf(state) }, time),
    why && h("p", { class: levelOf(state) === "critical" ? "bad" : "muted" }, why),
    more.length > 0 &&
      h(
        "p",
        { class: "muted" },
        more.flatMap(({ address, port, path }) => [address ? pageLink(address, {}, `Port ${port}${path && path !== "/" ? path : ""}`) : `Port ${port} opens on the server itself only`, " "]),
      ),
  );
}

export default {
  title: () => "Your services",
  least: [270, 200],
  metrics: () => ["launcher"],

  create(body, _settings, page) {
    const list = h("ul", { class: "apps" });
    const note = h("p", { class: "note", role: "status" });
    const wrong = h("p", { class: "note bad", role: "status" });
    body.append(wrong, list, note);
    let shown = "";
    return {
      update() {
        const { list: items, problem } = launcherOf(page.feed);
        const text = JSON.stringify([items, problem, page.picked]);
        if (text === shown) return;
        shown = text;
        wrong.textContent = problem ? `${FILE} has a mistake, so the last good list is shown. ${problem}` : "";
        note.textContent = items.length ? "" : emptyWords(page.feed.source("launcher"), `Containers with a web page appear here by themselves. Add others in ${FILE}.`);
        const at = list.contains(document.activeElement) ? [...list.querySelectorAll("a, button")].indexOf(document.activeElement) : -1;
        list.replaceChildren(...items.map((item) => row(item, page)));
        if (at >= 0) list.querySelectorAll("a, button")[at]?.focus({ preventScroll: true });
      },
    };
  },
};
