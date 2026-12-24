// Starts the page: the sign-in form, or the dashboards of the person who is signed in.

import { showSignIn } from "./account.js";
import { api, onSignedOut } from "./api.js";
import { showDashboards } from "./dashboards.js";
import { h } from "./dom.js";
import { useSavedMode } from "./theme.js";

const root = document.getElementById("app");
/** Ends whatever is on screen now. */
let leave = () => {};
let signedIn = false;

function gate(message = "") {
  leave();
  leave = () => {};
  signedIn = false;
  document.title = "Sign in";
  showSignIn(root, message, start);
}

async function start() {
  try {
    const server = await api("GET", "capabilities");
    leave();
    signedIn = true;
    leave = showDashboards(root, server, gate);
  } catch (error) {
    if (error.status === 401) return;
    leave();
    root.replaceChildren(
      h("main", { class: "gate" }, h("div", { class: "card" }, h("h1", {}, error.message), h("p", {}, error.hint), h("button", { class: "button main", onclick: start }, "Try again"))),
    );
  }
}

useSavedMode();
onSignedOut(() => gate(signedIn ? "Your session has ended. Sign in again." : ""));
start();
