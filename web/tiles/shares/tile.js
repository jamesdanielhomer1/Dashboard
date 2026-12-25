// Folders shared over SMB and NFS. No settings. A row opens to show who uses it.

import { api } from "../../api.js";
import { h } from "../../dom.js";
import { join, storage } from "../../format.js";
import { emptyWords } from "../../table.js";

const size = (bytes) => (bytes === null ? "–" : join(storage(bytes)));

export default {
  title: () => "Shares",
  least: [270, 150, 460],
  metrics: () => ["shares"],

  create(body, _settings, { feed }) {
    const rows = h("tbody");
    const heads = [["Share", "name"], ["Type", "third"], ["Size", "number"], ["Free", "number fourth"], ["Users", "number"]];
    const table = h("table", {}, h("thead", {}, h("tr", {}, heads.map(([name, kind]) => h("th", { class: kind }, name)))), rows);
    const note = h("p", { class: "note", role: "status" });
    body.classList.add("has-table");
    body.append(h("div", { class: "scroll" }, table), note);
    /** The share that is open, and the names of its files once they are known. */
    let open = null;
    let files = "";
    let shown = "";
    let stopped = false;

    async function look(name) {
      files = "";
      if (!shares().find((share) => share.name === name)?.open) return;
      let words;
      try {
        const answer = await api("GET", "shares/files");
        words = (answer.files[name] ?? []).join(", ");
      } catch (error) {
        words = error.message;
      }
      if (stopped || open !== name) return;
      files = words;
      draw();
    }

    const shares = () => feed.source("shares").details ?? [];

    function toggle(name) {
      open = open === name ? null : name;
      if (open) look(name);
      draw();
    }

    function more(share) {
      const { path, users, open: count } = share;
      const who = users === null ? "Who uses it is not known" : users.length ? `Connected: ${users.join(", ")}` : "No connections";
      const what = count ? `${count === 1 ? "1 open file" : `${count} open files`}${files ? `: ${files}` : ""}` : "No open files";
      return h("tr", { class: "more" }, h("td", { colspan: heads.length }, h("p", { class: "muted" }, path), h("p", {}, who), users && h("p", {}, what)));
    }

    function draw() {
      const list = shares();
      const text = JSON.stringify([list, open, files]);
      if (text === shown) return;
      shown = text;
      const focused = rows.contains(document.activeElement) ? document.activeElement.textContent : null;
      rows.replaceChildren(
        ...list.flatMap((share) => {
          const row = h(
            "tr",
            { class: `choice-row ${open === share.name ? "picked" : ""}`, onclick: () => toggle(share.name) },
            h("td", { class: "name" }, h("button", { class: "pick", "aria-expanded": String(open === share.name) }, share.name)),
            h("td", { class: "third muted" }, share.kinds.join(", ")),
            h("td", { class: "number", title: share.size === null ? "It is counted once a day, when the drives have time" : null }, size(share.size)),
            h("td", { class: "number fourth" }, size(share.free)),
            h("td", { class: "number" }, share.users === null ? "–" : String(share.users.length)),
          );
          return open === share.name ? [row, more(share)] : [row];
        }),
      );
      table.hidden = !list.length;
      note.textContent = list.length ? "" : emptyWords(feed.source("shares"), "Nothing is shared.");
      if (focused) [...rows.querySelectorAll("button")].find((button) => button.textContent === focused)?.focus({ preventScroll: true });
    }

    return { update: draw, stop: () => (stopped = true) };
  },
};
