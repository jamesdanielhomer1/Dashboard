import assert from "node:assert/strict";
import test from "node:test";
import { readOutput } from "./tile.js";

test("lines with a name and a value become figures", () => {
  assert.deepEqual(readOutput("Up=3\nall is well\n\nFree on / = 7G\nurl=http://a?b=c\n"), {
    figures: [["Up", "3"], ["Free on /", "7G"], ["url", "http://a?b=c"]],
    rest: "all is well",
  });
  assert.deepEqual(readOutput(`${"x".repeat(41)}=1`), { figures: [], rest: `${"x".repeat(41)}=1` });
});
