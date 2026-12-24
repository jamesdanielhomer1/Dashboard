import assert from "node:assert/strict";
import test from "node:test";
import { summary } from "./updates.js";

const one = (name, security = false) => ({ name, security });
const details = (packages, restart = { needed: false, kernel: null }) => ({ packages, restart });

test("nothing is said while it is not known", () => assert.equal(summary(null), null));

test("the first words count updates and name the security fixes", () => {
  assert.deepEqual(summary(details([])), { text: "Everything is up to date", fixes: "", restart: "" });
  assert.equal(summary(details([one("a")])).text, "1 update ready");
  const some = summary(details([one("a", true), one("b")]));
  assert.deepEqual([some.text, some.fixes], ["2 updates ready", "1 security fix: a"]);
  assert.equal(summary(details(["a", "b", "c", "d"].map((n) => one(n, true)))).fixes, "4 security fixes: a, b, c and more");
});

test("a restart names the new Linux version if there is one", () => {
  assert.equal(summary(details([], { needed: true, kernel: null })).restart, "Restart the server to finish an update.");
  assert.match(summary(details([], { needed: true, kernel: "7.1.0-5" })).restart, /^Linux 7\.1\.0-5 is installed\./);
});
