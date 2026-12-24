import assert from "node:assert/strict";
import test from "node:test";
import { pluginTiles, readMessage } from "./plugins.js";
import { clean } from "./tiles/plugin/tile.js";

test("only messages that make sense are taken from a plugin's page", () => {
  assert.deepEqual(readMessage({ hello: true }), ["hello", null]);
  assert.deepEqual(readMessage({ events: true }), ["events", null]);
  const ask = { id: 7, request: { read: "all" } };
  assert.deepEqual(readMessage(ask), ["request", ask]);
  assert.deepEqual(readMessage({ key: "3" }), ["key", "3"]);
  assert.equal(readMessage({ notify: "x".repeat(900) })[1].length, 200);
  for (const odd of [null, undefined, "hello", 5, {}, { hello: "yes" }, { id: "7", request: {} }, { id: 7, request: "x" }, { id: 7, request: null }, { key: "e" }, { key: "12" }, { notify: " " }, { notify: {} }]) {
    assert.equal(readMessage(odd), null, JSON.stringify(odd));
  }
});

test("tiles of plugins are offered like our own", () => {
  const plugin = { id: "notes", name: "Notes", tiles: [{ type: "last", name: "Last note", about: "", every: 5, settings: ["note"] }] };
  assert.deepEqual(pluginTiles([plugin]), [{ name: "notes/last", label: "Last note", about: "From the plugin Notes", settings: [{ name: "note", accepts: "text", required: false }] }]);
});

test("a tile takes only what it can draw", () => {
  const good = { status: "running", title: "T", text: "words", progress: 140, open: "a", tasks: [{ title: "One", status: "done", text: "fine" }] };
  assert.deepEqual(clean(good), { status: "running", title: "T", text: "words", progress: 100, open: "a", tasks: [{ title: "One", status: "done", text: "fine", open: "" }] });
  const odd = { status: "toString", title: {}, text: 5, progress: "half", tasks: [null, { title: "" }, { title: "Two", status: "maybe" }] };
  assert.deepEqual(clean(odd), { status: null, title: "", text: "", progress: null, open: "", tasks: [{ title: "Two", status: null, text: "", open: "" }] });
  assert.deepEqual(clean({ tasks: "many" }).tasks, []);
});
