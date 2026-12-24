// The panel for a live tile: its address and token, an update to try, and what can be sent.

import { api } from "./api.js";
import { h, toast } from "./dom.js";
import { facts } from "./facts.js";
import { openPanel } from "./panel.js";

const TITLE = "Send an update";
const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

/** The same update for a terminal. The token is not in it, so that it can be shown to others. */
export const curlOf = (address, text) =>
  `curl -X PATCH ${location.origin}/api/tiles/${address} \\\n  -H "Authorization: Bearer $TILE_TOKEN" \\\n  -d '${text.replaceAll("'", "'\\''")}'`;

export function openComposer(address, style) {
  openPanel(TITLE, () => {
    const el = h("div", { class: "sending" }, h("p", { class: "muted" }, "Asking the server."));
    api("POST", `live/${address}`, { style }).then((about) => el.replaceChildren(...fill(address, about)), (error) => el.replaceChildren(h("p", { class: "bad" }, `${error.message} ${error.hint ?? ""}`)));
    return el;
  });
}

function fill(address, { token, label, example, fields }) {
  let secret = token;
  let open = false;
  const shown = h("dd", {}, "hidden");
  const list = h("dl", {}, h("dt", {}, "Address"), h("dd", {}, `/api/tiles/${address}`), h("dt", {}, "Token"), shown);
  const show = h("button", { class: "button", onclick: () => ((open = !open), drawToken()) });
  function drawToken() {
    shown.replaceChildren(open ? h("code", {}, secret) : "hidden");
    show.textContent = open ? "Hide token" : "Show token";
  }
  drawToken();
  const replace = async () => {
    try {
      ({ token: secret } = await api("POST", `live/${address}/token`));
      drawToken();
      toast("Token replaced. The old one no longer works.");
    } catch (error) {
      fail(error);
    }
  };
  const text = h("textarea", { class: "input code-input", id: "update", rows: "9", spellcheck: "false", autocapitalize: "off" });
  text.value = JSON.stringify(JSON.parse(example), null, 2);
  const copy = () => navigator.clipboard.writeText(curlOf(address, text.value)).then(() => toast("Copied. Put the token in TILE_TOKEN first."), () => toast("Your browser did not allow copying."));

  const answer = h("pre", { hidden: true, tabindex: "0", role: "status", "aria-label": "Answer" });
  async function send(method) {
    let said;
    try {
      const update = JSON.parse(text.value);
      said = await api(method, `live/${address}/send`, update).then((body) => [200, body], (error) => [error.status ?? "", error.body ?? { error: error.message }]);
    } catch (error) {
      said = ["", { error: `Not valid JSON: ${error.message}` }];
    }
    answer.hidden = false;
    answer.className = said[0] === 200 ? "" : "bad";
    answer.textContent = `${said[0]} ${JSON.stringify(said[1], null, 1)}`.trim();
  }

  return [
    h("p", { class: "muted" }, "Anything that can send a web request can update this tile. This form does the same."),
    list,
    h("div", { class: "beside" }, show, h("button", { class: "button", onclick: replace }, "Replace token"), h("button", { class: "button", onclick: copy }, "Copy curl")),
    h("div", { class: "field" }, h("label", { for: "update" }, "Update, as JSON"), text),
    h("div", { class: "beside" }, h("button", { class: "button main", onclick: () => send("POST") }, "Send changes"), h("button", { class: "button", onclick: () => send("PUT") }, "Replace all")),
    answer,
    h("h3", {}, `Fields for ${label === "Custom HTML" ? label : label.toLowerCase()} tiles`),
    facts(fields.map(({ name, takes, required }) => [required ? `${name} (required)` : name, takes])),
    h("h3", {}, "Rules"),
    h("p", { class: "muted" }, 'Fields you leave out stay as they are. null clears a field. List items match by id, and "remove": true deletes one. A token can change its own tile and nothing else.'),
  ];
}
