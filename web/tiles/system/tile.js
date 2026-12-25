// The updates that wait, restarting and shutting down, and facts about the server. No settings.

import { actionButton, offersFor } from "../../doing.js";
import { h, setText } from "../../dom.js";
import { duration, join, memory, metric, moment } from "../../format.js";
import { levelOf, listOf } from "../../things.js";
import { summary, updatesOf } from "../../updates.js";

const BUTTONS = [["server.reboot", "Restart", "restart"], ["server.shutdown", "Shut down", "power"]];
const MOST = 3;

/** Services, virtual machines and containers that failed, need help or are off without having finished. */
export function needsLook(feed) {
  const some = (kind, wanted) => listOf(feed, kind).filter(wanted).map(({ name, state }) => ({ of: `${kind}:${name}`, name, state }));
  const bad = ({ state }) => ["critical", "warning"].includes(levelOf(state));
  return [...some("service", bad), ...some("vm", bad), ...some("container", (one) => bad(one) || one.state === "stopped")];
}

export default {
  title: () => "System",
  least: [250, 230, 460],
  metrics: () => [],

  create(body, _settings, page) {
    const { feed, server } = page;
    const { system } = server;
    const rows = {
      "Running since": () => {
        const at = feed.serverNow(performance.now());
        if (!system.started) return "";
        return at === null ? moment(system.started) : `${moment(system.started)}, ${duration(at - system.started)}`;
      },
      System: () => [system.os, `Linux ${system.kernel}`].filter(Boolean).join(", "),
      Memory: () => {
        const total = feed.source("memp").details?.total;
        const used = feed.value("memp");
        if (!total || used === null) return "";
        return `${memory((total * used) / 100).join(" ")} of ${memory(total).join(" ")} used`;
      },
      Address: () => location.hostname,
      Network: () => {
        if (feed.value("rx") === null) return "";
        const [into, out] = ["rx", "tx"].map((name) => join(metric(name, feed.value(name))));
        return `${into} in, ${out} out`;
      },
      Containers: () => {
        const all = listOf(feed, "container");
        return all.length ? `${all.filter(({ state }) => ["ok", "busy"].includes(levelOf(state)) || state === "unhealthy").length} of ${all.length} running` : "";
      },
    };
    const cells = Object.keys(rows).map((name) => [h("dt", {}, name), h("dd")]);
    const [ready, fixes, names, more] = [h("b"), h("span", { class: "bad" }), h("span", { class: "muted" }), h("em")];
    const restart = h("p", { class: "restart" });
    const updates = h("button", { class: "waits", onclick: () => page.openUpdates() }, h("span", {}, ready, h("small", {}, fixes, names)), more);
    const buttons = h("div", { class: "power" });
    const look = [h("dt", {}, "Needs a look"), h("dd")];
    body.append(updates, restart, buttons, h("dl", {}, look, cells.flat()));
    let shownButtons = "";
    let shownLook = "";

    function drawButtons() {
      const offers = offersFor("server", "", () => body.isConnected && drawButtons());
      const text = JSON.stringify(offers);
      if (text === shownButtons) return;
      shownButtons = text;
      buttons.replaceChildren(
        ...BUTTONS.map(([op, label, picture]) => actionButton(offers?.find((offer) => offer.op === op) ?? { op, ready: "later", why: "The server has not answered yet." }, "", { label, picture, small: false })),
      );
    }

    function drawLook() {
      const some = needsLook(feed);
      const text = JSON.stringify(some);
      if (text === shownLook) return;
      shownLook = text;
      for (const cell of look) cell.hidden = !some.length;
      const link = ({ of, name, state }, i) => [i ? ", " : "", h("button", { class: "link", onclick: () => page.follow(of) }, name), ` ${state}`];
      look[1].replaceChildren(...some.slice(0, MOST).flatMap(link), some.length > MOST ? ` and ${some.length - MOST} more` : "");
    }

    return {
      update() {
        const about = summary(updatesOf(feed));
        const waiting = updatesOf(feed)?.packages.length ?? 0;
        updates.hidden = !about;
        setText(ready, about?.text ?? "");
        const [count, list] = (about?.fixes ?? "").split(": ");
        setText(fixes, count && `${count}: `);
        setText(names, count ? list : waiting ? (updatesOf(feed).marks_security ? "None is marked as a security fix" : "It is not known which close security holes") : "");
        setText(more, waiting ? "What changes" : "Details");
        drawButtons();
        drawLook();
        setText(restart, about?.restart ?? "");
        restart.hidden = !about?.restart;
        Object.values(rows).forEach((words, i) => {
          const text = words();
          setText(cells[i][1], text);
          for (const cell of cells[i]) cell.hidden = !text;
        });
      },
    };
  },
};
