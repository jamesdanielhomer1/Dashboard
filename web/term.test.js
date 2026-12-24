import assert from "node:assert/strict";
import test from "node:test";
import { bytesOf, piecesOf, Screen, widthOf } from "./term.js";

const text = (screen) => screen.lines.map((line) => line.map((cell) => cell.c).join("").trimEnd());
const shown = (written, columns = 10, rows = 4) => {
  const screen = new Screen(columns, rows);
  screen.write(written);
  return screen;
};

test("text wraps, scrolls and is kept", () => {
  const screen = shown("one\r\ntwo\r\n0123456789ab\r\nend");
  assert.deepEqual(text(screen), ["two", "0123456789", "ab", "end"]);
  assert.equal(screen.history.length, 1);
  assert.equal(screen.scrolled, 1);
  assert.deepEqual([screen.x, screen.y], [3, 3]);
  // A line that is just full does not start a new one yet
  assert.deepEqual(text(shown("0123456789\r\nx")), ["0123456789", "x", "", ""]);
  assert.deepEqual(text(shown("\x1b[?7l0123456789ab")), ["012345678b", "", "", ""]);
});

test("the cursor goes where a program sends it", () => {
  const at = (written) => {
    const { x, y } = shown(written);
    return [x, y];
  };
  assert.deepEqual(at("\x1b[3;5H"), [4, 2]);
  assert.deepEqual(at("\x1b[99;99H"), [9, 3]);
  assert.deepEqual(at("\x1b[3;5H\x1b[2A\x1b[D"), [3, 0]);
  assert.deepEqual(at("\x1b[2B\x1b[3C\x1b[G"), [0, 2]);
  assert.deepEqual(at("a\t"), [8, 0]);
  assert.deepEqual(at("a\t\x1b[Z"), [0, 0]);
  assert.deepEqual(at("ab\b\b\b"), [0, 0]);
  assert.deepEqual(at("\x1b[2;3H\x1b7\x1b[H\x1b8"), [2, 1]);
  assert.deepEqual(at("\x1b[2dx"), [1, 1]);
});

test("parts can be erased, put in and taken out", () => {
  assert.deepEqual(text(shown("abcdef\x1b[3D\x1b[K")), ["abc", "", "", ""]);
  assert.deepEqual(text(shown("abcdef\x1b[3D\x1b[1K")), ["    ef", "", "", ""]);
  assert.deepEqual(text(shown("abcdef\x1b[4G\x1b[2P")), ["abcf", "", "", ""]);
  assert.deepEqual(text(shown("abc\x1b[2G\x1b[2@")), ["a  bc", "", "", ""]);
  assert.deepEqual(text(shown("abcd\x1b[2G\x1b[2X")), ["a  d", "", "", ""]);
  assert.deepEqual(text(shown("a\r\nb\r\nc\x1b[2;1H\x1b[J")), ["a", "", "", ""]);
  assert.deepEqual(text(shown("a\r\nb\r\nc\x1b[2;1H\x1b[1J")), ["", "", "c", ""]);
  assert.deepEqual(text(shown("a\r\nb\x1b[2J")), ["", "", "", ""]);
  assert.deepEqual(text(shown("a\r\nb\r\nc\x1b[2;1H\x1b[L")), ["a", "", "b", "c"]);
  assert.deepEqual(text(shown("a\r\nb\r\nc\x1b[1;1H\x1b[M")), ["b", "c", "", ""]);
  assert.deepEqual(text(shown("abc\r\x1b[4hX\x1b[4l")), ["Xabc", "", "", ""]);
});

test("a part of the screen can scroll alone", () => {
  const screen = shown("top\r\na\r\nb\r\nlow\x1b[2;3r\x1b[3;1H\r\nc");
  assert.deepEqual(text(screen), ["top", "b", "c", "low"]);
  assert.equal(screen.history.length, 0);
  screen.write("\x1b[2;1H\x1bM");
  assert.deepEqual(text(screen), ["top", "", "b", "low"]);
});

test("an editor gives the first screen back", () => {
  const screen = shown("shell$ \x1b[?1049h\x1b[Hvim\r\n\n\n\n\n");
  assert.equal(screen.history.length, 0);
  screen.write("\x1b[?1049l");
  assert.deepEqual(text(screen), ["shell$", "", "", ""]);
  assert.deepEqual([screen.x, screen.y], [7, 0]);
});

test("colours and looks", () => {
  const styles = (written) => piecesOf(shown(written, 30).lines[0]).map(({ text, style }) => [text, style.fg, style.bg, style.bold]);
  assert.deepEqual(styles("a\x1b[1;31mb\x1b[0mc"), [["a", null, null, false], ["b", 1, null, true], ["c", null, null, false]]);
  assert.deepEqual(styles("\x1b[38;5;208;48;2;1;2;255mx"), [["x", 208, "#0102ff", false]]);
  assert.deepEqual(styles("\x1b[38:2::9:8:7mx"), [["x", "#090807", null, false]]);
  assert.deepEqual(styles("\x1b[94;103mx\x1b[39;49my"), [["x", 12, 11, false], ["y", null, null, false]]);
  assert.equal(shown("\x1b[7mx").lines[0][0].s.inverse, true);
});

test("the place of the cursor is a piece of its own", () => {
  const line = shown("abc").lines[0];
  assert.deepEqual(piecesOf(line, 1).map((p) => [p.text, p.cursor]), [["a", false], ["b", true], ["c", false]]);
  assert.deepEqual(piecesOf(line, 5).map((p) => p.text), ["abc  ", " "]);
  assert.deepEqual(piecesOf(shown("").lines[0]), []);
});

test("letters that are wide, joined or drawn as boxes", () => {
  assert.deepEqual([widthOf("a"), widthOf("漢"), widthOf("🎬"), widthOf("\u0301"), widthOf("é")], [1, 2, 2, 0, 1]);
  const wide = shown("a漢b");
  assert.equal(wide.x, 4);
  assert.equal(piecesOf(wide.lines[0])[0].text, "a漢b");
  assert.equal(shown("e\u0301").lines[0][0].c, "e\u0301");
  assert.deepEqual(text(shown("012345678漢")), ["012345678", "漢", "", ""]);
  assert.equal(text(shown("\x1b(0lqk\x1b(Bq"))[0], "┌─┐q");
});

test("questions are answered and odd input does no harm", () => {
  const said = [];
  const screen = new Screen(10, 4, (words) => said.push(words));
  screen.write("ab\x1b[6n\x1b[c\x1b[5n");
  assert.deepEqual(said, ["\x1b[1;3R", "\x1b[?1;2c", "\x1b[0n"]);
  screen.write("\x1b]0;my title\x07\x1b]2;other\x1b\\\x1bPskip me\x1b\\\x1b[>4;1m\x1b[?1002h!");
  assert.equal(screen.title, "other");
  assert.equal(text(screen)[0], "ab!");
  screen.write("\x1b[99999999b\x1b[;H\x1b[0;0r\x1b[999999L\x1b[-5A\x1b[?h");
  assert.equal(screen.lines.length, 4);
  assert.ok(screen.lines.every((line) => line.length === 10));
  // Every beginning of a sequence can be followed by anything
  let seed = 7;
  const next = () => (seed = (seed * 48271) % 2147483647);
  for (let i = 0; i < 20000; i++) screen.write(["\x1b", "[", "]", "?", ";", String.fromCodePoint(next() % 256), String(next() % 40), "漢"][next() % 8]);
  assert.equal(screen.lines.length, 4);
  assert.ok(screen.lines.every((line) => line.length === 10), "every line keeps its length");
});

test("another size keeps the line with the cursor", () => {
  const screen = shown("a\r\nb\r\nc\r\nd");
  screen.resize(5, 2);
  assert.deepEqual(text(screen), ["c", "d"]);
  assert.equal(screen.history.length, 2);
  assert.deepEqual([screen.x, screen.y], [1, 1]);
  screen.resize(12, 3);
  assert.deepEqual(text(screen), ["c", "d", ""]);
  assert.ok(screen.lines.every((line) => line.length === 12));
});

test("a smaller screen under an editor keeps the line with its cursor", () => {
  const screen = shown("a\r\nb\r\nc\r\nd\x1b[?1049heditor");
  screen.resize(5, 2);
  screen.write("\x1b[?1049l");
  assert.deepEqual(text(screen), ["c", "d"]);
  assert.equal(screen.history.length, 2);
  assert.deepEqual([screen.x, screen.y], [1, 1]);
});

test("keys become what a shell expects", () => {
  const screen = shown("");
  const key = (name, more = {}) => bytesOf({ key: name, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...more }, screen);
  assert.equal(key("Enter"), "\r");
  assert.equal(key("Backspace"), "\x7f");
  assert.equal(key("c", { ctrlKey: true }), "\x03");
  assert.equal(key("[", { ctrlKey: true }), "\x1b");
  assert.equal(key("ArrowUp"), "\x1b[A");
  assert.equal(key("ArrowLeft", { ctrlKey: true }), "\x1b[1;5D");
  assert.equal(key("Delete"), "\x1b[3~");
  assert.equal(key("F1"), "\x1bOP");
  assert.equal(key("b", { altKey: true }), "\x1bb");
  assert.equal(key("Tab", { shiftKey: true }), "\x1b[Z");
  for (const name of ["a", "Shift", "Dead"]) assert.equal(key(name), null);
  assert.equal(key("@", { ctrlKey: true, altKey: true }), null, "AltGr");
  assert.equal(key("r", { metaKey: true }), null);
  screen.write("\x1b[?1h");
  assert.equal(key("ArrowUp"), "\x1bOA");
});
