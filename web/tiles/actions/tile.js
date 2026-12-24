// Buttons that do something to the server. Setting: buttons, such as "container.restart films".

import { actionButton, offersFor } from "../../doing.js";
import { h } from "../../dom.js";
import { find, wayOf } from "../../things.js";

export const USUAL = ["server.reboot", "server.shutdown"];

/** "container.restart films" as { op, target, of }. */
export function parts(button) {
  const [op, ...words] = button.split(" ");
  const target = words.join(" ");
  const kind = op.split(".")[0];
  return { op, target, of: kind === "server" ? "server" : `${kind}:${target}` };
}

export default {
  title: () => "Actions",
  least: [200, 110],
  metrics: () => [],

  create(body, { buttons = USUAL }, page) {
    let shown = "";
    const all = buttons.map(parts);
    function update() {
      const offers = all.map(({ op, of }) => {
        return offersFor(of, wayOf(find(page.feed, of)), update)?.find((offer) => offer.op === op);
      });
      const text = JSON.stringify(offers);
      if (text === shown) return;
      shown = text;
      body.replaceChildren(
        h(
          "div",
          { class: "acts" },
          all.map(({ op, target }, i) => {
            const offer = offers[i] ?? { op, label: op.split(".")[1], ready: "later", why: "The server has not answered yet." };
            return actionButton(offer, target, { small: false, label: target ? `${offer.label} ${target}` : offer.label });
          }),
        ),
      );
    }
    return { update };
  },
};
