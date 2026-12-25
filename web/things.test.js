import assert from "node:assert/strict";
import test from "node:test";
import { entriesOf, rank, results } from "./search.js";
import { addressOf, find, fits, inOrder, levelOf, split, troubleOf } from "./things.js";
import { sorted } from "./table.js";
import { follows, Lines, passes } from "./tiles/logs/lines.js";

const page = (more) => ({ host: null, port: 8080, path: "", secure: false, local: false, ...more });
const item = (name, state, pages, more) => ({ name, about: null, kind: "container", of: name, state, pages, ...more });
const feedOf = (sources) => ({ source: (name) => ({ state: "ok", details: sources[name] ?? null }) });

test("a page is opened at the address the dashboard was opened with", () => {
  assert.equal(addressOf(page(), "box.example"), "http://box.example:8080/");
  assert.equal(addressOf(page({ secure: true, port: 443, path: "/a" }), "10.0.0.2"), "https://10.0.0.2/a");
  assert.equal(addressOf(page({ port: 80 }), "[fd00::1]"), "http://[fd00::1]/");
  assert.equal(addressOf(page({ host: "fd00::2", secure: true }), "box"), "https://[fd00::2]:8080/");
  assert.equal(addressOf(page({ host: "router.example", port: null }), "box"), "http://router.example/");
});

test("a page only for the server itself has no address elsewhere", () => {
  assert.equal(addressOf(page({ local: true }), "box"), null);
  assert.equal(addressOf(page({ local: true }), "localhost"), "http://localhost:8080/");
});

test("things are found by kind and name", () => {
  const feed = feedOf({ containers: [{ name: "a" }], services: { services: [{ name: "x@y:z" }], timers: [] } });
  assert.deepEqual(split("service:x@y:z"), ["service", "x@y:z"]);
  assert.deepEqual(split("all"), ["all", null]);
  assert.deepEqual(split(null), [null, null]);
  assert.equal(find(feed, "container:a").name, "a");
  assert.equal(find(feed, "service:x@y:z").name, "x@y:z");
  assert.equal(find(feed, "drive:sda"), undefined);
  assert.equal(find(feed, null), undefined);
  assert.equal(find(feed, "all"), undefined);
  assert.equal(levelOf("running"), "ok");
  assert.equal(levelOf("something new"), "off");
  assert.ok(fits(" PHO ", null, "photos"));
  assert.ok(!fits("x", null, "photos"));
});

test("what needs a look comes first", () => {
  const states = ["stopped", "running", "failed", "unhealthy", "starting", "running"].map((state, i) => ({ state, i }));
  assert.deepEqual(inOrder(states).map((t) => t.i), [2, 3, 4, 1, 5, 0]);
});

test("the best name comes first", () => {
  const order = ["photos", "Photos old", "my photos", "telephotos"].map((name) => rank("Photos", name));
  assert.deepEqual(order, [0, 1, 2, 3]);
  assert.equal(rank("old films", "films", "the old ones"), 4);
  assert.equal(rank("music", "films"), Infinity);
});

test("typing a service's name finds its web page before anything else", () => {
  const feed = feedOf({
    launcher: { list: [item("Films", "running", [page()], { of: "jellyfin" }), item("Notes", "stopped", [page()]), item("Two", "running", [page({ port: 1 }), page({ port: 2 })])] },
    containers: [{ name: "films", state: "running" }, { name: "jellyfin", state: "running" }],
  });
  const shown = [];
  const entries = entriesOf(feed, (of) => shown.push(of), [{ name: "Films", about: "Dashboard" }], "box");
  assert.equal(results(" ", entries)[0].about, "Dashboard", "places to go come first");
  const [first, ...rest] = results("fil", entries);
  assert.equal(first.address, "http://box:8080/");
  assert.deepEqual(rest.map((e) => e.about), ["Dashboard", "container, running"]);
  const [stopped] = results("notes", entries);
  assert.match(stopped.about, /^stopped/);
  assert.equal(stopped.address, undefined);
  stopped.run();
  assert.deepEqual(shown, ["container:Notes"]);
  assert.deepEqual(results("two", entries).map((e) => e.about), ["Open port 1", "Open port 2"]);
});

test("a virtual machine offers what fits it", () => {
  const feed = feedOf({ vms: [{ name: "ha", state: "running" }, { name: "win11", state: "shut off" }, { name: "sleepy", state: "asleep" }] });
  const did = [];
  const entries = entriesOf(feed, () => {}, [], "box", (...what) => did.push(what.join(" ")));
  const names = (typed) => results(typed, entries).map((entry) => entry.name);
  assert.deepEqual(names("ha"), ["ha", "Shut down ha", "Reboot ha", "Force stop ha"]);
  assert.deepEqual(names("win11"), ["win11", "Start win11"]);
  assert.deepEqual(names("sleepy"), ["sleepy"]);
  results("start win11", entries)[0].run();
  assert.deepEqual(did, ["vm:win11 vm.start"]);
  assert.deepEqual(["shut off", "shutting down", "crashed"].map(levelOf), ["off", "busy", "critical"]);
});

test("a log keeps its newest lines and starts over after a break", () => {
  const lines = new Lines();
  const many = Array.from({ length: 1100 }, (_, i) => ({ text: String(i) }));
  assert.equal(lines.add([]), false);
  assert.equal(lines.add(many), true);
  assert.equal(lines.list.length, 1000);
  assert.equal(lines.list[0].text, "100");
  assert.equal(lines.add([{ text: "new" }]), false);
  assert.equal(lines.list.at(-1).id, 1100);
  lines.restart();
  assert.equal(lines.list.length, 1000);
  assert.equal(lines.add([{ text: "again" }]), true);
  assert.deepEqual(lines.list, [{ text: "again", id: 1101 }]);
});

test("lines are chosen by level and words, and notes always show", () => {
  const line = { level: 4, from: "sshd", text: "Bad password" };
  assert.ok(passes(line, "warnings", "PASS"));
  assert.ok(passes(line, "all", "ssh"));
  assert.ok(!passes(line, "errors", ""));
  assert.ok(!passes(line, "all", "good"));
  assert.ok(!passes({ text: "x" }, "warnings", ""));
  assert.ok(passes({ text: "x", note: true }, "errors", "good"));
});

test("a log tile follows what is selected if that has a log", () => {
  assert.equal(follows("selected", "container:a"), "container:a");
  assert.equal(follows("selected", "drive:sda"), "all");
  assert.equal(follows("selected", null), "all");
  assert.equal(follows("kernel", "container:a"), "kernel");
});

test("an old list says that it is old", () => {
  const feed = (state, error) => ({ source: (name) => ({ state, error, details: name === "containers" ? [{ name: "films", state: "running" }] : null }) });
  assert.equal(troubleOf(feed("ok"), "container"), "");
  assert.equal(troubleOf(feed("error", "Docker is stopped"), "container"), "Docker is stopped");
  assert.match(troubleOf(feed("absent"), "container"), /no longer/);
  const shown = entriesOf(feed("error", "Docker is stopped"), () => {}, [], "box").find((entry) => entry.name === "films");
  assert.equal(shown.about, "container, was running");
  assert.equal(shown.level, "off");
});

test("a table sorts numbers and words, and what is unknown stays last", () => {
  const list = [{ n: "b10", v: 2 }, { n: "b9", v: null }, { n: "a", v: 10 }];
  const by = (key, down) => sorted(list, (item) => item[key], down).map((item) => item.n);
  assert.deepEqual(by("n", false), ["a", "b9", "b10"]);
  assert.deepEqual(by("n", true), ["b10", "b9", "a"]);
  assert.deepEqual(by("v", false), ["b10", "a", "b9"]);
  assert.deepEqual(by("v", true), ["a", "b10", "b9"]);
  assert.equal(list[0].n, "b10");
});

test("a thing can be started or stopped from the search box", () => {
  const feed = { source: (name) => ({ state: "ok", details: name === "containers" ? [{ name: "films", state: "running" }] : null }) };
  const did = [];
  const entries = entriesOf(feed, () => {}, [], "box", (of, op) => did.push([of, op]));
  results("stop films", entries)[0].run();
  assert.deepEqual(did, [["container:films", "container.stop"]]);
});
