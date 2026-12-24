import assert from "node:assert/strict";
import test from "node:test";
import * as L from "./layout.js";

const tile = (title, more = {}) => ({ type: "audit", title, ...more });
const load = (root) => L.withIds(structuredClone(root));
/** A layout as short text: [a|b] side by side, [a/b] above each other, <a,b> tabs. */
function brief(part) {
  if (!part) return "nothing";
  const size = part.size ? `:${part.size}` : "";
  if (part.columns) return `[${part.columns.map(brief).join("|")}]${size}`;
  if (part.rows) return `[${part.rows.map(brief).join("/")}]${size}`;
  if (part.tabs) return `<${part.tabs.map(brief).join(",")}>${size}`;
  return part.title + size;
}
const id = (root, title) => L.walk(root).find((p) => p.title === title).id;
const start = () =>
  load({ rows: [{ size: 25, columns: [tile("a"), tile("b")] }, { size: 75, columns: [{ size: 60, tabs: [tile("c"), tile("d")] }, tile("e", { size: 40 })] }] });

test("moves tiles beside, onto and into each other", () => {
  const go = (what, to, where) => {
    const root = start();
    return brief(L.move(root, id(root, what), id(root, to), where));
  };
  assert.equal(brief(start()), "[[a|b]:25/[<c,d>:60|e:40]:75]");
  assert.equal(go("a", "e", "swap"), "[[e|b]:25/[<c,d>:60|a:40]:75]");
  assert.equal(go("a", "b", "right"), "[[b|a]:25/[<c,d>:60|e:40]:75]");
  assert.equal(go("a", "e", "right"), "[b:25/[<c,d>:60|e:20|a:20]:75]");
  assert.equal(go("a", "e", "above"), "[b:25/[<c,d>:60|[a/e]:40]:75]");
  assert.equal(go("a", "e", "tab"), "[b:25/[<c,d>:60|<e,a>:40]:75]");
  assert.equal(go("a", "c", "tab"), "[b:25/[<c,d,a>:60|e:40]:75]");
  assert.equal(go("c", "b", "below"), "[[a|[b/c]]:25/[d:60|e:40]:75]");
  assert.equal(go("c", "d", "left"), "[[a|b]:25/[c:30|d:30|e:40]:75]");
  assert.equal(go("c", "d", "tab"), brief(start()), "it is already there");
  assert.equal(go("a", "a", "left"), brief(start()), "not beside itself");
});

test("a place with tabs moves as a whole", () => {
  const root = start();
  const tabs = L.placeOf(root, id(root, "c"));
  assert.equal(brief(L.move(root, tabs.id, id(root, "a"), "left")), "[[<c,d>:25|a:25|b:50]:25/e:75]");
});

test("removing the last tiles leaves nothing", () => {
  let root = start();
  for (const name of ["a", "c", "e", "b"]) root = L.remove(root, id(root, name));
  assert.equal(brief(root), "d");
  assert.equal(L.remove(root, root.id), null);
  assert.equal(brief(L.add(null, tile("x"), undefined, "tab")), "x");
});

test("adding below everything takes a part of the space", () => {
  assert.equal(brief(L.addBelow(start(), tile("x"))), "[[a|b]:17.5/[<c,d>:60|e:40]:52.5/x:30]");
  assert.equal(brief(L.addBelow(load(tile("a")), tile("x"), 0.5)), "[a/x]");
});

test("lists inside lists of the same kind become one", () => {
  const root = load({ columns: [tile("a", { size: 50 }), { size: 50, columns: [tile("b"), tile("c")] }, { rows: [] }] });
  assert.equal(brief(L.tidy(root)), "[a:50|b:25|c:25]");
  const untouched = load({ columns: [tile("a", { size: 3 }), tile("b", { size: 1 })] });
  assert.equal(brief(L.tidy(untouched)), "[a:3|b:1]", "sizes that need no change are left alone");
});

test("parts keep their number in the file, and copies have none", () => {
  const root = load({ columns: [tile("a", { from: 1 }), tile("b", { from: 2 })], from: 0 });
  const moved = L.move(structuredClone(root), id(root, "a"), id(root, "b"), "tab");
  assert.deepEqual(L.toSend(moved), { tabs: [tile("b", { from: 2 }), tile("a", { from: 1 })] });
  const copied = L.copy(root);
  assert.deepEqual(L.toSend(copied), { columns: [tile("a"), tile("b")] });
  assert.notEqual(copied.columns[0].id, root.columns[0].id);
});

test("tiles that did not change keep their id when a file is read again", () => {
  const before = start();
  const after = L.withIds({ columns: [tile("e", { from: 9 }), tile("new"), { title: "a", type: "audit" }] }, before);
  assert.equal(after.columns[0].id, id(before, "e"));
  assert.equal(after.columns[2].id, id(before, "a"));
  assert.ok(!L.walk(before).some((p) => p.id === after.columns[1].id));
  const twins = L.withIds({ rows: [tile("e"), tile("e")] }, before);
  assert.notEqual(twins.rows[0].id, twins.rows[1].id);
});

test("two layouts are compared by what they say", () => {
  assert.ok(L.same(start(), start()));
  assert.ok(L.same(null, null));
  assert.ok(!L.same(start(), null));
  assert.ok(!L.same(load(tile("a")), load(tile("a", { size: 2 }))));
});

const least = () => [100, 50];
const all = () => true;

test("space is shared by size, but never below the smallest", () => {
  assert.deepEqual(L.share(300, [2, 1], [0, 0]), [200, 100]);
  assert.deepEqual(L.share(300, [9, 1], [0, 100]), [200, 100]);
  assert.deepEqual(L.share(300, [8, 1, 1], [0, 60, 90]), [150, 60, 90]);
  assert.deepEqual(L.share(100, [1, 1], [100, 100]), [50, 50]);
  assert.deepEqual(L.minOf(start(), 10, least, all), [210, 110]);
});

test("everything gets a box, and hidden tiles take no space", () => {
  const root = start();
  const box = { x: 0, y: 0, width: 1010, height: 410 };
  const { places, splits } = L.arrange(root, box, 10, least, all);
  assert.deepEqual(places.get(id(root, "a")), { x: 0, y: 0, width: 500, height: 100 });
  assert.deepEqual(places.get(id(root, "e")), { x: 610, y: 110, width: 400, height: 300 });
  assert.equal(places.size, 4);
  assert.equal(splits.length, 3);
  const hidden = L.arrange(root, box, 10, least, (t) => t.title !== "a");
  assert.deepEqual(hidden.places.get(id(root, "b")), { x: 0, y: 0, width: 1010, height: 100 });
  assert.equal(hidden.splits.length, 2);
  assert.equal(L.arrange(root, box, 10, least, () => false).places.size, 0);
});

test("moving a split changes two neighbours and stops at the smallest size", () => {
  const box = { x: 0, y: 0, width: 1000, height: 400 };
  const root = load({ columns: [tile("a"), tile("b"), tile("c", { size: 2 })] });
  const [first] = L.arrange(root, box, 0, least, all).splits;
  const by = (pixels) => brief(L.moveSplit(structuredClone(root), first, pixels));
  assert.equal(by(50), "[a:38.3|b:28.3|c:33.3]");
  assert.equal(by(9999), "[a:56.7|b:10|c:33.3]");
  assert.equal(by(-9999), "[a:10|b:56.7|c:33.3]");
  // A hidden tile between the two keeps its share.
  const [only] = L.arrange(root, box, 0, least, (t) => t.title !== "b").splits;
  const moved = L.moveSplit(root, only, 100);
  assert.equal(brief(moved), "[a:40|b:33.3|c:26.7]");
});

test("finds the neighbour in a direction", () => {
  const root = start();
  const { places } = L.arrange(root, { x: 0, y: 0, width: 1010, height: 410 }, 10, least, all);
  const at = (name, way) => L.find(root, L.neighbour(places, id(root, name), way))?.title;
  assert.equal(at("a", "right"), "b");
  assert.equal(at("b", "left"), "a");
  assert.equal(at("a", "left"), undefined);
  assert.equal(at("b", "below"), "e");
  assert.equal(at("e", "above"), "b");
});

test("the tab that opens first stays the same one", () => {
  const load3 = () => load({ open_tab: 2, tabs: [tile("a"), tile("b"), tile("c")] });
  const opened = (root) => root.tabs[(root.open_tab ?? 1) - 1].title;
  for (const [gone, first] of [["a", "b"], ["b", "a"], ["c", "b"]]) {
    const root = load3();
    assert.equal(opened(L.remove(root, id(root, gone))), first);
    const other = load3();
    const moved = L.move(other, id(other, gone), other.id, "right");
    assert.equal(opened(moved.columns[0]), first);
  }
});

test("a tile for a place that is gone goes below everything", () => {
  assert.equal(brief(L.add(load({ columns: [tile("a"), tile("b")] }), tile("x"), "gone", "tab")), "[[a|b]:70/x:30]");
});
