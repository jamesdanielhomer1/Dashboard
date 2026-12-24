// Signing in, and the account menu: theme, sessions, signing out.

import { api } from "./api.js";
import { h, icon, toast } from "./dom.js";
import { moment } from "./format.js";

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

const themeOf = () => document.documentElement.dataset.mode;

export function useSavedTheme() {
  document.documentElement.dataset.mode = localStorage.getItem("mode") === "dark" ? "dark" : "light";
}

/** The button that switches between light and dark. `changed` runs after a switch. */
export function themeButton(changed) {
  const button = h("button", { class: "button square", onclick: flip });
  function show() {
    const next = themeOf() === "dark" ? "light" : "dark";
    button.replaceChildren(icon(next === "dark" ? "moon" : "sun"));
    button.setAttribute("aria-label", `Use ${next} colours`);
  }
  function flip() {
    const next = themeOf() === "dark" ? "light" : "dark";
    document.documentElement.dataset.mode = next;
    localStorage.setItem("mode", next);
    show();
    changed();
  }
  show();
  return button;
}

/** "Firefox on Linux", worked out from what the browser sends. */
export function browserName(text) {
  const browser = [["Edg", "Edge"], ["OPR", "Opera"], ["Firefox", "Firefox"], ["Chrome", "Chrome"], ["Safari", "Safari"]].find(([mark]) => text.includes(mark));
  const system = [["Android", "Android"], ["iPhone", "iPhone"], ["iPad", "iPad"], ["Windows", "Windows"], ["Mac OS", "Mac"], ["Linux", "Linux"]].find(([mark]) => text.includes(mark));
  return [browser?.[1] ?? "Unknown browser", system && `on ${system[1]}`].filter(Boolean).join(" ");
}

/** The account button, which opens a window with sessions and signing out. */
export function accountButton(server, signedOut) {
  return h("button", { class: "button", "aria-haspopup": "dialog", onclick: open }, icon("user"), server.user);

  function open() {
    const list = h("ul", { class: "sessions" });
    const close = () => dialog.close();
    const dialog = h(
      "dialog",
      { "aria-label": "Account", onclose: () => dialog.remove() },
      h("header", {}, h("h2", {}, server.user), h("button", { class: "button square", "aria-label": "Close", onclick: close }, icon("close"))),
      h("p", { class: "muted" }, `You are signed out after ${server.timeout_minutes} minutes without activity.`),
      h("h3", {}, "Where you are signed in"),
      list,
      h(
        "footer",
        {},
        h("button", { class: "button", onclick: () => out("logout-all") }, "Sign out everywhere"),
        h("button", { class: "button main", onclick: () => out("logout") }, "Sign out"),
      ),
    );

    async function out(path) {
      try {
        await api("POST", path);
      } catch (error) {
        if (error.status !== 401) {
          toast(`${error.message} ${error.hint}`);
          return;
        }
      }
      close();
      signedOut(path === "logout" ? "You are signed out." : "You are signed out everywhere.");
    }

    async function end(id) {
      try {
        await api("DELETE", `sessions/${id}`);
        toast("That session has ended.");
      } catch (error) {
        toast(`${error.message} ${error.hint}`);
      }
      load();
    }

    async function load() {
      try {
        const answer = await api("GET", "sessions");
        list.replaceChildren(
          ...answer.sessions.map((s) =>
            h(
              "li",
              {},
              h("div", {}, h("b", {}, browserName(s.browser)), h("span", { class: "muted" }, `${s.address}, last used ${moment(s.seen)}`)),
              s.id === answer.this ? h("span", { class: "muted" }, "This one") : h("button", { class: "button", onclick: () => end(s.id) }, "End"),
            ),
          ),
        );
      } catch (error) {
        list.replaceChildren(h("li", {}, `${error.message} ${error.hint}`));
      }
    }

    document.body.append(dialog);
    dialog.showModal();
    load();
  }
}
