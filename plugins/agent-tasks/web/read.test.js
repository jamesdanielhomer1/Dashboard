import assert from "node:assert/strict";
import { test } from "node:test";
import { inline, read } from "./read.js";

test("reads paragraphs, headings, lists and quotes", () => {
  const text = "# Done\n\nOne line\nand the next.\n\n- a\n- b\n  goes on\n1. first\n2) second\n\n> said\n> twice\n\n---\nEnd";
  assert.deepEqual(read(text), [
    { kind: "heading", text: "Done" },
    { kind: "paragraph", text: "One line\nand the next." },
    { kind: "list", numbered: false, items: ["a", "b goes on"] },
    { kind: "list", numbered: true, items: ["first", "second"] },
    { kind: "quote", text: "said twice" },
    { kind: "paragraph", text: "End" },
  ]);
});

test("code stays as it was written, also while it is still coming", () => {
  assert.deepEqual(read("```rust\nfn a() {\n\n  - b\n}\n```\nafter"), [
    { kind: "code", language: "rust", text: "fn a() {\n\n  - b\n}" },
    { kind: "paragraph", text: "after" },
  ]);
  assert.deepEqual(read("```\nhalf"), [{ kind: "code", language: "", text: "half" }]);
  assert.equal(read("````\n```\ninside\n```\n````")[0].text, "```\ninside\n```");
});

test("a table keeps its lines together", () => {
  const [table, next, ...rest] = read("| a | b |\n|---|---|\n| 1 | 2 |\n\n| other |");
  assert.equal(table.text, "| a | b |\n|---|---|\n| 1 | 2 |");
  assert.equal(next.text, "| other |");
  assert.equal(rest.length, 0);
});

test("finds code, strong words and marks of steps in a line", () => {
  assert.deepEqual(inline("Use `**x**` and **this**, see [s2].", ["s1", "s2"]), [
    { kind: "text", text: "Use " },
    { kind: "code", text: "**x**" },
    { kind: "text", text: " and " },
    { kind: "strong", text: "this" },
    { kind: "text", text: ", see " },
    { kind: "step", text: "s2" },
    { kind: "text", text: "." },
  ]);
});

test("drops a mark of a step that is not there, and shows where a link goes", () => {
  assert.deepEqual(inline("a [s9] b", ["s1"]), [{ kind: "text", text: "a  b" }]);
  assert.deepEqual(inline("[docs](https://example.com/a) and [https://b.c](https://b.c)"), [{ kind: "text", text: "docs (https://example.com/a) and https://b.c" }]);
  assert.deepEqual(inline("<b>[x](javascript:alert)</b>"), [{ kind: "text", text: "<b>[x](javascript:alert)</b>" }]);
});
