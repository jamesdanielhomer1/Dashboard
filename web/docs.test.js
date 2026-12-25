// The documents for people say what the program does: links work, and lists are complete.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const at = (path, from = new URL("../", import.meta.url)) => new URL(path, from);
const read = (path) => readFileSync(at(path), "utf8");
const PAGES = ["README.md", "docs/INSTALL.md", "docs/GUIDE.md", "docs/SECURITY.md"];

/** The names that GitHub gives to the headings of a page, for links to them. */
function headings(text) {
  const outside = text.replace(/^ *```[\s\S]*?^ *```/gm, "");
  const names = [...outside.matchAll(/^#+ (.+)$/gm)];
  return names.map(([, name]) => name.toLowerCase().replace(/[^\w\- ]/g, "").replaceAll(" ", "-"));
}

/** The first two cells of each row in the table under a heading. */
function table(page, heading) {
  const part = read(page).split(`\n## ${heading}\n`)[1].split("\n## ")[0];
  const rows = part.split("\n").filter((line) => line.startsWith("| "));
  return rows.slice(2).map((row) => row.split("|").slice(1, 3).map((cell) => cell.trim().replaceAll("`", "")));
}

test("links between the documents lead somewhere", () => {
  for (const page of PAGES) {
    const links = [...read(page).matchAll(/\]\((?!https?:)([^)#]*)(?:#([^)]+))?\)/g)];
    assert.ok(links.length > 0, page);
    for (const [link, path, heading] of links) {
      const target = path ? at(path, at(page)) : at(page);
      assert.ok(existsSync(target), `${page}: ${link}`);
      if (heading) assert.ok(headings(readFileSync(target, "utf8")).includes(heading), `${page}: ${link}`);
    }
  }
});

test("the guide lists every hotkey of the page", () => {
  const list = read("web/dashboards.js").match(/^const KEYS = \[\n([\s\S]*?)^\];/m)[1];
  const keys = [...list.matchAll(/\["(.+?)", "(.+?)"\]/g)].map(([, key, words]) => [key, words]);
  assert.ok(keys.length > 10);
  assert.deepEqual(table("docs/GUIDE.md", "Hotkeys"), keys);
});

test("the guide lists every tile", () => {
  const list = read("crates/mainlib/src/dashboards/layout.rs").match(/pub const TILE_TYPES[\s\S]*?^\];/m)[0];
  const tiles = [...list.matchAll(/name: "(.+?)",\s+label: "(.+?)"/g)].map(([, name, label]) => [label, name]);
  assert.ok(tiles.length > 20);
  assert.deepEqual(table("docs/GUIDE.md", "Every tile"), tiles);
});
