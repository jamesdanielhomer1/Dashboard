import assert from "node:assert/strict";
import { test } from "node:test";
import * as words from "./words.js";

const MINUTE = 60_000;
const step = (id, status, more = {}) => ({ id, title: `Step ${id}`, status, files: [], ...more });
const agent = (more = {}) => ({ status: "running", live: true, stopping: false, heard: 0, doing_since: 0, asks: [], steps: [step("s1", "done"), step("s2", "running"), step("s3", "queued"), step("s4", "skipped")], ...more });

test("a plan counts what is done, without the skipped steps", () => {
  assert.equal(words.progressOf(agent()), 33);
  assert.equal(words.progressOf(agent({ steps: [] })), null);
  assert.equal(words.currentStep(agent()).id, "s2");
  assert.equal(words.currentStep(agent({ steps: [step("s1", "done"), step("s2", "queued")] })).id, "s2");
  assert.equal(words.currentStep(agent({ status: "done" })), null);
});

test("the line above the chat says what goes on", () => {
  assert.equal(words.headline(agent(), 0), "Working on step 2 of 3");
  assert.equal(words.headline(agent({ steps: [] }), 0), "Working");
  assert.equal(words.headline(agent({ stopping: true }), 0), "Stopping");
  assert.equal(words.headline(agent({ status: "blocked" }), 0), "Waiting for your answer");
});

test("an agent is quiet after five minutes without a sign, but only while it works", () => {
  assert.equal(words.headline(agent(), 5 * MINUTE), "Working on step 2 of 3");
  assert.equal(words.headline(agent(), 6 * MINUTE), "No word for 6m");
  assert.equal(words.isQuiet(agent({ doing_since: 3 * MINUTE }), 6 * MINUTE), false);
  assert.equal(words.isQuiet(agent({ status: "blocked" }), 60 * MINUTE), false);
});

test("an agent rests only when its run is over", () => {
  assert.equal(words.isResting(agent({ live: false, status: "done" })), true);
  assert.equal(words.isResting(agent({ live: true, status: "done" })), false);
  assert.equal(words.isResting(agent({ live: false, status: "blocked" })), false);
});

test("times, tokens and dollars are short", () => {
  assert.deepEqual([900, 61_000, 7_500_000, 90_000_000].map(words.time), ["1s", "1m", "2h 5m", "1d 1h"]);
  assert.equal(words.ago(3000), "just now");
  assert.equal(words.ago(120_000), "2m ago");
  assert.deepEqual([[900, 40], [148_000, 200], [999_000, 600], [1_200_000, 0]].map(([input, output]) => words.tokens({ input, output })), ["940 tokens", "148k tokens", "1.0M tokens", "1.2M tokens"]);
  assert.deepEqual([1.523, 0.004, 0].map(words.dollars), ["$1.52", "under $0.01", "$0.00"]);
  assert.equal(words.count(1, "file"), "1 file");
  assert.equal(words.count(0, "file"), "0 files");
});

test("an answer says what it was made with", () => {
  const models = [{ id: "claude-opus-5-6", name: "Opus 5.6" }];
  const locals = [{ name: "qwen", think: true }, { name: "plain", think: false }];
  const label = (choice) => words.sentWith({ effort: "xhigh", thinking: false, ...choice }, models, locals);
  assert.equal(label({ model: "claude-opus-5-6" }), "Opus 5.6, extra high effort");
  assert.equal(label({ model: "local:qwen" }), "qwen, thinking off");
  assert.equal(label({ model: "local:plain" }), "plain");
  assert.equal(label({ model: "local:gone" }), "gone");
});

test("the first open question comes first", () => {
  const questions = [{ text: "A?", answer: "yes" }, { text: "B?", answer: null }];
  const asks = [{ id: "q1", need: { questions } }];
  assert.equal(words.firstNeed(agent()), null);
  assert.equal(words.firstNeed(agent({ asks })).index, 1);
  assert.equal(words.firstNeed(agent({ asks })).question.text, "B?");
  const permission = { title: "Run it" };
  assert.equal(words.firstNeed(agent({ asks: [{ id: "q2", need: { permission } }] })).permission, permission);
});

test("text that asks something back is not taken for an answer", () => {
  for (const text of ["Why do you ask?", "what is that", "Red or blue?", "explain the first one"]) assert.equal(words.readsLikeQuestion(text), true, text);
  for (const text of ["Red", "Use the second one", "island blue", ""]) assert.equal(words.readsLikeQuestion(text), false, text);
});
