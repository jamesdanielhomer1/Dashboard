import assert from "node:assert/strict";
import test from "node:test";
import * as model from "../web/model.js";

const flow = () => ({ name: "Test", description: "", cards: [
  { id: "a", type: "command", name: "A", to: ["b"], at: [0, 0] },
  { id: "b", type: "log", name: "B", to: ["c"], at: [300, 0] },
  { id: "c", type: "approve", name: "C", at: [600, 0] },
] });
const ids = (flow) => flow.cards.map((card) => card.id);
const box = (x, y, w = 100, h = 50) => ({ x, y, w, h });

test("ids are readable and never the same", () => {
  assert.equal(model.newId("Read the log!", new Set()), "read-the-log");
  assert.equal(model.newId("Read the log", new Set(["read-the-log", "read-the-log-2"])), "read-the-log-3");
  assert.equal(model.newId("日本", new Set()), "card");
  assert.equal(model.newId(`${"a".repeat(39)} b`, new Set()), "a".repeat(39));
});

test("a new card has what its kind needs", () => {
  const made = flow();
  const card = model.addCard(made, { name: "approve", kind: "human", title: "Approve it" }, [12, 18], "alex");
  assert.deepEqual(card, { id: "approve-it", type: "approve", name: "Approve it", at: [10, 20], who: "alex" });
  assert.deepEqual(model.addCard(made, { name: "note", kind: "area", title: "Write a note" }, [0, 0], "alex").size, [200, 120]);
  assert.equal(model.addCard(made, { name: "group", kind: "area", title: "New group" }, [0, 0], "alex").id, "group");
  assert.equal(made.cards.length, 6);
});

test("lines are drawn once, and never to a note or the same card", () => {
  const made = flow();
  made.cards.push({ id: "n", type: "note", name: "N" });
  assert.equal(model.connect(made, "a", "c"), null);
  assert.deepEqual(made.cards[0].to, ["b", "c"]);
  assert.match(model.connect(made, "a", "c"), /already/);
  for (const [from, to] of [["a", "a"], ["a", "n"], ["n", "a"], ["a", "x"], ["x", "a"]]) assert.match(model.connect(made, from, to), /cannot/);
  model.disconnect(made, "a", "b");
  assert.deepEqual(model.lines(made), [{ from: "a", to: "c" }, { from: "b", to: "c" }]);
  assert.deepEqual(model.before(made, "c").map((card) => card.id), ["a", "b"]);
  assert.deepEqual(model.after(made, "a").map((card) => card.id), ["c"]);
});

test("a deleted card takes its lines with it", () => {
  const made = flow();
  model.removeCards(made, new Set(["b"]));
  assert.deepEqual(ids(made), ["a", "c"]);
  assert.deepEqual(model.lines(made), []);
});

test("copies keep the lines between them only", () => {
  const made = flow();
  const copies = model.addCopies(made, made.cards.slice(0, 2));
  assert.deepEqual([...copies], ["a-2", "b-2"]);
  assert.deepEqual(model.lines(made).at(-1), { from: "a-2", to: "b-2" });
  assert.deepEqual(made.cards.at(-1).at, [340, 40]);
  assert.deepEqual(made.cards[0].at, [0, 0]);
});

test("a group holds the smaller things whose middle is in it", () => {
  const boxes = new Map([["g", box(0, 0, 400, 300)], ["in", box(350, 100, 90)], ["out", box(360, 100)], ["big", box(-100, -100, 600, 500)]]);
  assert.deepEqual(model.inside("g", boxes), ["in"]);
});

test("the box around several, and a free place beside them", () => {
  assert.equal(model.bounds([]), null);
  assert.deepEqual(model.bounds([box(10, 20), box(-50, 100)]), { x: -50, y: 20, w: 160, h: 130 });
  assert.deepEqual(model.freeSpot(box(1, 2), []), [0, 0]);
  assert.deepEqual(model.freeSpot(box(0, 0), [box(0, 0)]), [0, 80]);
});

test("a line goes around the cards in its way", () => {
  const [from, to] = [box(0, 0), box(400, 100)];
  const straight = model.route(from, to, [from, to]);
  assert.deepEqual([straight[0], straight.at(-1)], [[109, 25], [389, 125]]);
  assert.equal(straight.length, 4);
  const wall = box(200, 90, 100, 80);
  const around = model.route(from, to, [from, to, wall]);
  for (let i = 1; i < around.length; i++) {
    const [[ax, ay], [bx, by]] = [around[i - 1], around[i]];
    const through = Math.max(ax, bx) > wall.x && Math.min(ax, bx) < wall.x + wall.w && Math.max(ay, by) > wall.y && Math.min(ay, by) < wall.y + wall.h;
    assert.ok(!through, `${around}`);
  }
  const back = model.route(to, from, [from, to]);
  assert.equal(back.length, 6);
});

test("corners are rounded, and a straight line stays one", () => {
  assert.equal(model.pathOf([[0, 0], [50, 0], [50, 50]]), "M0,0L41,0Q50,0 50,9L50,50");
  assert.equal(model.pathOf([[0, 0], [0, 0], [50, 0]]), "M0,0L0,0L50,0");
});

test("the first look keeps cards readable, the second shows all", () => {
  assert.deepEqual(model.viewOf(null, 800, 600), { x: 400, y: 300, z: 1 });
  const wide = { x: 100, y: 50, w: 3000, h: 200 };
  const first = model.viewOf(wide, 800, 600, true);
  assert.equal(first.z, 1);
  assert.equal(first.x + wide.x * first.z, 34);
  const all = model.viewOf(wide, 800, 600);
  assert.ok(all.z < 0.26 && wide.x * all.z + all.x > 20);
  assert.equal(model.viewOf({ x: 0, y: 0, w: 1e6, h: 10 }, 800, 600).z, 0.15);
  assert.equal(model.viewOf({ x: 0, y: 0, w: 10, h: 10 }, 800, 600).z, 1);
});

test("a person's change takes off the mark of an agent, moving a card does not", () => {
  const old = flow();
  for (const card of old.cards) card.edited_by = "Ops";
  const now = structuredClone(old);
  now.cards[0].name = "Other";
  now.cards[1].at = [5, 5];
  model.clearMarks(old, now);
  assert.deepEqual(now.cards.map((card) => card.edited_by), [undefined, "Ops", "Ops"]);
});

test("an empty value is taken out", () => {
  const card = { name: "A", who: "alex", controls: ["x"], settings: {} };
  model.put(card, "who", "");
  model.put(card, "controls", []);
  model.put(card, "model", null);
  model.put(card, "name", "B");
  model.put(card.settings, "tries", 0);
  assert.deepEqual(card, { name: "B", settings: { tries: 0 } });
});

test("a run says what it waits for, and what a step was given", () => {
  const steps = { a: { state: "unknown", result: "" }, b: { state: "done", result: "line 1" }, c: { state: "needs_you", result: "" } };
  const run = { state: "needs_you", workflow: flow(), steps };
  assert.deepEqual(model.waitsFor(run).map((card) => card.id), ["a", "c"]);
  assert.deepEqual(model.inputs(run, "c"), [{ name: "B", text: "line 1" }]);
  assert.deepEqual(model.inputs(run, "b"), [], "an empty result is not shown");
  assert.deepEqual(["queued", "running", "needs_you", "done", "failed", "stopped"].filter((state) => model.isOver({ state })), ["done", "failed", "stopped"]);
});

test("the summary counts people and changes", () => {
  const types = new Map([["command", { kind: "system", changes: true }], ["log", { kind: "data" }], ["approve", { kind: "human" }]]);
  const made = flow();
  assert.equal(model.sentence(made, types), "A person steps in once, and 1 step changes the server.");
  made.cards = [made.cards[1]];
  assert.equal(model.sentence(made, types), "No person steps in, and nothing changes the server.");
  made.cards = [..."ab"].flatMap((id) => [{ id, type: "command" }, { id, type: "approve" }]);
  assert.equal(model.sentence(made, types), "A person steps in twice, and 2 steps change the server.");
});

test("times name the day only when it is another one", () => {
  const now = new Date(2026, 11, 24, 12, 0);
  assert.equal(model.when(new Date(2026, 11, 24, 3, 5).getTime(), now), "03:05");
  assert.equal(model.when(new Date(2026, 11, 23, 3, 5).getTime(), now), "23 Dec 03:05");
});
