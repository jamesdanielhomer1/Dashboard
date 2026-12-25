import assert from "node:assert/strict";
import test from "node:test";
import tile from "./tile.js";

/** As much of a page as a terminal needs. `caret` says whether letters reach the field, as in Chromium. */
function page() {
  const state = { caret: false, selected: false, sent: "" };
  class El extends EventTarget {
    constructor(tag) {
      super();
      this.tag = tag;
      this.style = {};
      this.classList = { toggle() {} };
      this.children = [];
      this.words = "";
    }
    get value() {
      return this.words;
    }
    set value(words) {
      if (words !== this.words) state.caret = true;
      this.words = words;
    }
    append(...children) {
      this.children.push(...children);
    }
    replaceChildren(...children) {
      this.children = children;
    }
    setAttribute() {}
    getBoundingClientRect() {
      return { width: 0, height: 0 };
    }
    focus() {
      state.caret = true;
    }
    setSelectionRange() {
      state.caret = true;
    }
  }
  class Socket {
    static OPEN = 1;
    readyState = 1;
    send(data) {
      if (typeof data !== "string") state.sent += new TextDecoder().decode(data);
    }
  }
  const made = [];
  Object.assign(globalThis, {
    document: { createElement: (tag) => made[made.push(new El(tag)) - 1], createElementNS: (_, tag) => new El(tag) },
    location: { host: "box:8443" },
    ResizeObserver: class {
      observe() {}
    },
    WebSocket: Socket,
    requestAnimationFrame() {},
    getSelection: () => ({
      isCollapsed: !state.selected,
      removeAllRanges() {
        state.selected = state.caret = false;
      },
    }),
  });
  tile.create(new El("div"), {}, { server: { user: "alex" } });
  made.find((el) => el.tag === "button").dispatchEvent(new Event("click"));
  const keys = made.find((el) => el.tag === "textarea");
  const press = (key) => {
    const event = Object.assign(new Event("keydown", { cancelable: true }), { key });
    keys.dispatchEvent(event);
    if (event.defaultPrevented || !state.caret) return;
    keys.value += key;
    keys.dispatchEvent(new Event("input"));
  };
  return { state, press };
}

test("after Enter the next line can be typed without a click", () => {
  const { state, press } = page();
  for (const key of ["l", "s", "Enter", "p", "w", "d", "Enter", "ArrowUp", "x", "Backspace", "y"]) press(key);
  assert.equal(state.sent, "ls\rpwd\r\x1b[Ax\x7fy");
});

test("typing clears what is selected and goes on", () => {
  const { state, press } = page();
  state.selected = true;
  for (const key of ["Enter", "a", "b"]) press(key);
  assert.equal(state.selected, false);
  assert.equal(state.sent, "\rab");
});
