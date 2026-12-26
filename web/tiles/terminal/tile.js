// A shell on the server, or inside a container. Setting: container. The page also opens the console
// of a virtual machine with it, as `vm`.

import { h, icon } from "../../dom.js";
import { bytesOf, piecesOf, Screen } from "../../term.js";

const SHOWN = 1000;

/** The 256 colours that programs can name. The first 16 come from the style sheet. */
function colourOf(value) {
  if (typeof value === "string") return value;
  if (value < 16) return `var(--term${value})`;
  if (value >= 232) return `rgb(${[8, 8, 8].map((n) => n + (value - 232) * 10).join()})`;
  const part = (n) => (n ? 55 + n * 40 : 0);
  const n = value - 16;
  return `rgb(${[Math.floor(n / 36), Math.floor(n / 6) % 6, n % 6].map(part).join()})`;
}

function draw(row, line, at) {
  row.replaceChildren(
    ...piecesOf(line, at).map(({ text, style, cursor }) => {
      const names = ["bold", "dim", "italic", "under", "struck", "hidden"].filter((name) => style[name]);
      if (cursor) names.push("cursor");
      const el = h("span", { class: names.join(" ") || null }, text || " ");
      let { fg, bg } = style;
      if (style.bold && typeof fg === "number" && fg < 8) fg += 8;
      // Black or white on a colour: the colours are chosen for text on the page, so the page's own goes with them.
      if (!style.inverse && typeof bg === "number" && bg < 16 && [null, 0, 7, 8, 15].includes(fg)) fg = "var(--plot)";
      if (style.inverse) {
        el.style.color = bg === null ? "var(--plot)" : colourOf(bg);
        el.style.background = fg === null ? "var(--text)" : colourOf(fg);
      } else {
        if (fg !== null) el.style.color = colourOf(fg);
        if (bg !== null) el.style.background = colourOf(bg);
      }
      return el;
    }),
  );
}

/** One shell and its screen. It goes on while its tile is not on the page. */
class Terminal {
  /** `inside` is empty, or holds the container or vm. */
  constructor(inside, page) {
    this.inside = inside;
    this.page = page;
    this.keys = h("textarea", { class: "keys-in", "aria-label": "Terminal. Shift and Escape leaves it", autocapitalize: "off", autocomplete: "off", spellcheck: "false" });
    this.past = h("div", {});
    this.now = h("div", {});
    this.paper = h("div", { class: "paper-term" }, this.past, this.now);
    this.probe = h("span", { class: "probe", "aria-hidden": "true" }, "0".repeat(50));
    this.note = h("p", { class: "note", role: "status" });
    this.again = h("button", { class: "button small", hidden: true, onclick: () => this.open() }, "Start again");
    this.el = h("div", { class: "terminal" }, this.probe, this.paper, this.keys, this.note, this.again);
    this.shown = 0;
    this.waiting = false;
    this.watcher = new ResizeObserver(() => this.measure());
    this.watcher.observe(this.paper);
    this.listen();
    this.open();
  }

  get alive() {
    return this.socket !== null;
  }

  size() {
    const width = this.probe.getBoundingClientRect().width / 50;
    const height = this.probe.getBoundingClientRect().height;
    if (!width || !this.paper.clientWidth) return null;
    return [Math.min(500, Math.max(10, Math.floor((this.paper.clientWidth - 12) / width))), Math.min(300, Math.max(3, Math.floor((this.paper.clientHeight - 8) / height)))];
  }

  measure() {
    const size = this.size();
    if (!size || !this.screen) return;
    if (size[0] === this.screen.columns && size[1] === this.screen.rows) return;
    this.screen.resize(...size);
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(size.join(" "));
    this.later();
  }

  open() {
    const [columns, rows] = this.size() ?? [80, 24];
    this.screen = new Screen(columns, rows, (text) => this.send(text));
    this.shown = 0;
    this.past.replaceChildren();
    this.now.replaceChildren();
    this.note.textContent = "Connecting";
    this.again.hidden = true;
    const query = new URLSearchParams({ columns, rows, ...this.inside });
    const mine = new WebSocket(`wss://${location.host}/api/terminal?${query}`);
    this.socket = mine;
    mine.binaryType = "arraybuffer";
    const words = new TextDecoder();
    let opened = false;
    mine.onopen = () => {
      opened = true;
      this.note.textContent = "";
      this.measure();
      // The size may have changed since this was asked for.
      mine.send(`${this.screen.columns} ${this.screen.rows}`);
    };
    mine.onmessage = ({ data }) => {
      this.screen.write(words.decode(data, { stream: true }));
      this.later();
    };
    mine.onclose = () => {
      this.socket = null;
      this.note.textContent = opened ? "This terminal has ended." : "The terminal did not open. It may be switched off, too many may be open, or the server does not answer.";
      this.again.hidden = false;
      if (document.activeElement === this.keys) this.again.focus();
      this.later();
    };
  }

  close() {
    this.watcher.disconnect();
    this.socket?.close();
    this.socket = null;
  }

  send(text) {
    if (this.socket?.readyState !== WebSocket.OPEN) return;
    const bytes = new TextEncoder().encode(text);
    // The server takes 64 KB at once.
    for (let at = 0; at < bytes.length; at += 32_768) this.socket.send(bytes.subarray(at, at + 32_768));
  }

  listen() {
    const { keys, paper } = this;
    const typed = (text) => {
      this.send(text);
      this.page.active?.();
      // Only if something is selected: this also takes the caret out of the field in Chromium,
      // and then no letter arrives until the next click.
      if (!getSelection().isCollapsed) {
        getSelection().removeAllRanges();
        keys.setSelectionRange(0, 0);
      }
      paper.scrollTop = paper.scrollHeight;
    };
    keys.addEventListener("keydown", (event) => {
      // The keys of the page do not count here.
      event.stopPropagation();
      if (event.isComposing) return;
      if (event.key === "Escape" && event.shiftKey) {
        keys.blur();
        return;
      }
      const control = event.ctrlKey && !event.altKey;
      const letter = event.key.toLowerCase();
      // Copy if something is selected, and paste the way the browser does.
      if (control && letter === "c" && !getSelection().isCollapsed) {
        navigator.clipboard?.writeText(getSelection().toString());
        event.preventDefault();
        return;
      }
      if (control && letter === "v") return;
      if (event.shiftKey && (event.key === "PageUp" || event.key === "PageDown")) {
        paper.scrollBy(0, paper.clientHeight * (event.key === "PageUp" ? -0.9 : 0.9));
        event.preventDefault();
        return;
      }
      const text = bytesOf(event, this.screen);
      if (text === null) return;
      event.preventDefault();
      typed(text);
    });
    // Letters come this way, also those of a phone or from several keys.
    keys.addEventListener("input", (event) => {
      if (event.isComposing) return;
      if (keys.value) typed(keys.value.replaceAll("\n", "\r"));
      keys.value = "";
    });
    keys.addEventListener("compositionend", () => {
      if (keys.value) typed(keys.value);
      keys.value = "";
    });
    keys.addEventListener("paste", (event) => {
      event.preventDefault();
      const text = event.clipboardData.getData("text").replaceAll("\r\n", "\r").replaceAll("\n", "\r").replaceAll("\x1b", "");
      typed(this.screen.brackets ? `\x1b[200~${text}\x1b[201~` : text);
    });
    for (const kind of ["focus", "blur"]) keys.addEventListener(kind, () => this.el.classList.toggle("typing", kind === "focus"));
    paper.addEventListener("mouseup", () => getSelection().isCollapsed && keys.focus({ preventScroll: true }));
  }

  /** Draws once for all that came in the meantime. */
  later() {
    if (this.waiting) return;
    this.waiting = true;
    requestAnimationFrame(() => {
      this.waiting = false;
      this.draw();
    });
  }

  draw() {
    const { screen, past, now, paper } = this;
    const atEnd = paper.scrollHeight - paper.scrollTop - paper.clientHeight < 30;
    const fresh = Math.min(screen.scrolled - this.shown, screen.history.length, SHOWN);
    this.shown = screen.scrolled;
    if (screen.history.length === 0) past.replaceChildren();
    else if (fresh > 0) {
      past.append(
        ...screen.history.slice(-fresh).map((line) => {
          const row = h("div", {});
          draw(row, line, -1);
          return row;
        }),
      );
      while (past.childElementCount > SHOWN) past.firstElementChild.remove();
    }
    past.hidden = Boolean(screen.other);
    while (now.childElementCount > screen.rows) now.lastElementChild.remove();
    while (now.childElementCount < screen.rows) now.append(h("div", {}));
    screen.lines.forEach((line, y) => {
      const at = screen.cursor && this.alive && y === screen.y ? screen.x : -1;
      const row = now.children[y];
      if (row.line === line && !line.changed && row.at === at) return;
      draw(row, line, at);
      line.changed = false;
      row.line = line;
      row.at = at;
    });
    if (atEnd) paper.scrollTop = paper.scrollHeight;
  }
}

/**
 * Shells that lost their tile, for example because another dashboard is open. The next tile of
 * the same kind takes one up again, so that work goes on.
 */
const idle = [];

/** Ends all shells without a tile, when the person signs out. */
export function closeTerminals() {
  for (const terminal of idle.splice(0)) terminal.close();
}

export default {
  title: ({ container, vm }) => (vm ? `Console of ${vm}` : container ? `Terminal in ${container}` : "Terminal"),
  least: [320, 220],
  metrics: () => [],

  create(body, { container, vm, start = false }, page) {
    const inside = vm ? { vm } : container ? { container } : {};
    const same = (one) => one.inside.vm === inside.vm && one.inside.container === inside.container;
    let terminal = null;
    const show = (one) => {
      terminal = one;
      one.page = page;
      body.replaceChildren(one.el);
      one.paper.scrollTop = one.paper.scrollHeight;
    };
    const begin = () => {
      show(new Terminal(inside, page));
      terminal.keys.focus({ preventScroll: true });
    };
    /** Takes up a shell that lost its tile. */
    const take = () => {
      const at = idle.findIndex((one) => same(one) && one.alive);
      if (at >= 0) show(idle.splice(at, 1)[0]);
      return at >= 0;
    };
    if (page.server.terminal === false) {
      body.append(h("p", { class: "muted" }, "The terminal is switched off on this server. It can be switched on with terminal: true in /etc/mainlib/config.yaml."));
    } else if (take()) {
      if (start) requestAnimationFrame(() => terminal?.keys.focus({ preventScroll: true }));
    } else if (start) requestAnimationFrame(begin);
    else {
      // Looking at a page starts no shell: there is room for a few only, and each is in the action log.
      const about = container ? `Open a shell in ${container}` : `Open a shell as ${page.server.user}`;
      body.append(h("button", { class: "paper-term ready", onclick: begin }, icon("terminal"), about));
    }
    return {
      // A tile that is made anew comes before the old one goes, so its shell may come later.
      update() {
        if (!terminal && !start) take();
      },
      stop() {
        if (terminal?.alive) idle.push(terminal);
        else terminal?.close();
        terminal = null;
      },
    };
  },
};
