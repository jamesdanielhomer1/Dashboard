// Signing in, and the account menu.

import { api } from "./api.js";
import { h, icon } from "./dom.js";
import { duration } from "./format.js";
import { openMenu } from "./menu.js";

/** Shows the sign-in form in `root`. `done` runs after a correct password. */
export function showSignIn(root, message, done) {
  const user = h("input", { id: "user", name: "username", autocomplete: "username", autocapitalize: "none", spellcheck: "false", required: true });
  const password = h("input", { id: "password", name: "password", type: "password", autocomplete: "current-password", required: true });
  const button = h("button", { class: "button main" }, "Sign in");
  const problem = h("p", { class: "message", role: "alert" }, message);
  problem.hidden = !message;

  function say(text) {
    problem.textContent = text;
    problem.hidden = !text;
  }

  function countDown(seconds) {
    button.disabled = seconds > 0;
    button.textContent = seconds > 0 ? `Locked, try again in ${seconds} s` : "Sign in";
    if (seconds > 0 && button.isConnected) setTimeout(() => countDown(seconds - 1), 1000);
  }

  async function submit(event) {
    event.preventDefault();
    if (button.disabled) return;
    button.disabled = true;
    button.textContent = "Checking";
    try {
      await api("POST", "login", { user: user.value.trim(), password: password.value });
      done();
      return;
    } catch (error) {
      say(`${error.message} ${error.hint}`);
      countDown(error.wait);
    }
    password.value = "";
    password.focus();
  }

  root.replaceChildren(
    h(
      "main",
      { class: "gate" },
      h(
        "form",
        { class: "card", onsubmit: submit },
        h("h1", {}, "Sign in"),
        h("p", { class: "muted" }, "Use your Linux account on this server."),
        problem,
        h("label", { for: "user" }, "User"),
        user,
        h("label", { for: "password" }, "Password"),
        password,
        button,
      ),
    ),
  );
  user.focus();
}

/** What someone is on this server, in two or three words. */
const roleOf = ({ root, sudo }) => (root ? "Full control" : sudo ? "Administrator" : "Standard user");

function mayDo({ root, sudo, docker, vms }) {
  if (root) return ["Everything on this server"];
  const list = [sudo && "Change the system, with your password", docker && "Start and stop containers", vms && "Start and stop virtual machines"].filter(Boolean);
  return list.length ? list : ["Look at everything, change nothing"];
}

/**
 * The account button with its menu. `security` and `log` open those, `items()` gives
 * what else is in the menu, and `signOut(path)` ends this session or all of them.
 */
export function accountButton(server, { security, log, items, signOut }) {
  const button = h("button", { class: "button", "aria-haspopup": "menu", onclick: open }, icon("user"), h("span", {}, server.user));
  return button;

  function open() {
    const role = h("span", {}, `On ${server.system.hostname}`);
    const may = h("ul");
    const since = h("small");
    const places = h("span", {}, "Where you are signed in");
    const last = h("span", {}, "What you did here");
    const head = [h("div", { class: "who" }, h("span", { class: "face", "aria-hidden": "true" }, server.user[0].toUpperCase()), h("div", {}, h("b", {}, server.user), role)), may, since];
    openMenu(
      button,
      [
        { name: "Security and sessions", icon: "shield", about: places, run: security },
        { name: "My action log", icon: "list", about: last, run: log },
        null,
        ...items(),
        null,
        { name: "Log out or switch user", icon: "power", run: () => signOut("logout") },
      ],
      { name: "Account", head, wide: true },
    );

    // The menu is there at once, and these words follow. Without them it works as well.
    const later = (path, show) => api("GET", path).then(show).catch(() => {});
    later("account", ({ rights }) => {
      if (!rights) return;
      role.textContent = `${roleOf(rights)} on ${server.system.hostname}`;
      may.replaceChildren(...mayDo(rights).map((words) => h("li", {}, icon("check"), words)));
    });
    later("sessions", ({ sessions, this: mine }) => {
      const me = sessions.find((one) => one.id === mine);
      if (me) since.textContent = `Signed in ${ago(me.started)} from ${me.address}`;
      places.textContent = sessions.length > 1 ? `Signed in on ${sessions.length} devices` : "Only this device";
    });
    later("log?mine=true", ({ lines }) => {
      const line = lines.find((one) => one.target && one.result.startsWith("ok"));
      last.textContent = line ? `${line.action} ${line.target}, ${ago(line.at)}` : "Nothing changed yet";
    });
  }
}

const ago = (at) => (Date.now() - at < 60_000 ? "just now" : `${duration(Date.now() - at)} ago`);
