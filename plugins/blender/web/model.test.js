import assert from "node:assert/strict";
import { test } from "node:test";

import { SAME, compose, invert, multiply, placeOf, point, rotationOf } from "./math.js";
import { CORNER, boxOf, bytesOf, cameraLens, eyeOf, firstLook, joined, matrixOf, momentAt, movedBy, onPlane, pick, placesOf, toView } from "./model.js";

const near = (a, b, size = 1e-6) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < size, `${a} is not ${b}`));

/** One triangle at z = 0, from 0,0 to 2,0 and 0,2, behind another mesh of one triangle. */
const BEFORE = 3 * CORNER;
function shapes() {
  const bytes = new Uint8Array(BEFORE + 3 * CORNER);
  const data = new DataView(bytes.buffer, BEFORE);
  data.setUint16(CORNER, 65535, true);
  data.setUint16(2 * CORNER + 2, 65535, true);
  return bytes;
}
const object = (name, more = {}) => ({ name, type: "mesh", location: [0, 0, 0], rotation: [0, 0, 0], scale: [1, 1, 1], hidden: false, parent: null, world: SAME, base: SAME, ...more });
const at = (x, y, z) => compose([x, y, z], [0, 0, 0], [1, 1, 1]);
const scene = (objects, shown, more = {}) => ({ objects, shown, meshes: [{ from: BEFORE, count: 3, low: [0, 0, 0], size: [2, 2, 1], parts: [[0, 3, null]] }], camera: null, movement: null, frames: { start: 1, end: 10, now: 1, rate: 24 }, ...more });
const none = new Map();

test("a matrix and its way back undo each other", () => {
  const m = compose([1, -2, 3], [30, 40, 50], [2, 0.5, -1]);
  near(multiply(m, invert(m)), SAME);
  near(point(invert(m), point(m, [4, 5, 6])), [4, 5, 6]);
  assert.equal(invert(compose([0, 0, 0], [0, 0, 0], [1, 0, 1])), null);
});

test("rotations are read back as they were set", () => {
  for (const turns of [[30, 40, 50], [-100, 10, 170], [0, 0, 0], [20, 90, 0], [20, -90, 0]]) near(rotationOf(compose([0, 0, 0], turns, [2, 3, 4])), turns, 1e-4);
});

test("rotations turn the same way as in Blender", () => {
  // From Blender 5.3.1: the start scene's camera
  near(compose([7.35889, -6.92579, 4.95831], [63.559, 0, 46.692], [1, 1, 1]), [0.685921, 0.727676, 0, 0, -0.324013, 0.305421, 0.895396, 0, 0.651558, -0.61417, 0.445271, 0, 7.358891, -6.925791, 4.958309, 1], 2e-5);
  near(compose([0, 0, 0], [37.261, 3.164, 106.936], [1, 1, 1]).slice(0, 3), [-0.290865, 0.955171, -0.055189], 2e-5);
});

test("a changed object takes its children along", () => {
  const all = scene([object("a"), object("b", { parent: "a", location: [1, 0, 0], world: at(1, 0, 0) }), object("c")], []);
  const places = placesOf(all, new Map([["a", { location: [0, 0, 5] }]]), 1);
  near(placeOf(places.get("b").world), [1, 0, 5]);
  assert.equal(places.get("c").moved, null);
  // Both changed: the child moves within its parent
  const both = placesOf(all, new Map([["a", { location: [0, 0, 5] }], ["b", { location: [2, 0, 0] }]]), 1);
  near(placeOf(both.get("b").world), [2, 0, 5]);
});

test("moving things are where they are at that frame", () => {
  const movement = { frames: [1, 5, 9], tracks: { a: [SAME, at(4, 0, 0), at(8, 0, 0)] } };
  const all = scene([object("a")], [], { movement });
  assert.equal(momentAt(movement, 6), 1);
  near(placeOf(placesOf(all, none, 9).get("a").world), [8, 0, 0]);
  near(placeOf(placesOf(all, none, 1).get("a").world), [0, 0, 0]);
});

test("objects in a circle do not stop the page", () => {
  const all = scene([object("a", { parent: "b" }), object("b", { parent: "a" })], []);
  assert.equal(placesOf(all, none, 1).size, 2);
});

test("the nearest object under the pointer is picked", () => {
  const all = scene([object("low"), object("high")], [[0, "low", SAME], [0, "high", at(0, 0, 3)]]);
  const places = (drafts) => placesOf(all, drafts, 1);
  const look = (drafts, x = 0.5) => pick(all, shapes(), places(drafts), drafts, [x, 0.5, 10], [0, 0, -1]);
  assert.equal(look(none), "high");
  assert.equal(look(new Map([["high", { hidden: true }]])), "low");
  assert.equal(look(new Map([["high", { location: [9, 0, 0] }]])), "low");
  assert.equal(look(none, 1.9), null);
});

test("the first look is from the camera", () => {
  const eye = [0, -8, 0];
  const camera = object("Camera", { type: "camera", world: compose(eye, [90, 0, 0], [1, 1, 1]) });
  const look = firstLook(scene([camera], [[0, "x", at(-1, -1, 0)]], { camera: "Camera" }));
  near(eyeOf(look), eye);
  near(matrixOf(look), camera.world);
  // Without one everything is in view
  const free = firstLook(scene([], [[0, "x", SAME]]));
  near(free.target, [1, 1, 0.5]);
  assert.ok(free.far > 3);
  assert.equal(boxOf(scene([], [])), null);
  assert.ok(firstLook(scene([], [])).far > 1);
});

test("the camera goes to where the view is, also inside a parent", () => {
  const look = { target: [1, 2, 3], far: 6, turn: 0.4, tilt: 0.3 };
  const camera = object("Camera", { base: compose([5, 5, 5], [10, 20, 30], [1, 1, 1]) });
  const { location, rotation } = toView(camera, look, null);
  near(multiply(camera.base, compose(location, rotation, [1, 1, 1])), matrixOf(look), 1e-3);
});

test("moving through the world is turned into the space of the parent", () => {
  const turned = object("a", { base: compose([0, 0, 0], [0, 0, 90], [2, 2, 2]) });
  near(movedBy(turned, [0, 4, 0]), [2, 0, 0]);
});

test("the picture of the camera fits in the view", () => {
  const camera = { lens: 50, sensor: 36, flat: false };
  for (const shape of [0.5, 1, 1.5, 3]) {
    const { all, part } = cameraLens(camera, [1920, 1080], shape);
    near([all[0] / all[1]], [shape]);
    near([Math.max(...part)], [0.9]);
    near([(all[0] * part[0]) / (all[1] * part[1])], [16 / 9]);
    near([all[0] * part[0]], [0.36]);
  }
});

test("a ray meets a plane only in front of it", () => {
  near(onPlane([0, 0, 5], [0, 0, -1], [0, 0, 1], [0, 0, 1]), [0, 0, 1]);
  assert.equal(onPlane([0, 0, 5], [0, 0, 1], [0, 0, 1], [0, 0, 1]), null);
  assert.equal(onPlane([0, 0, 5], [1, 0, 0], [0, 0, 1], [0, 0, 1]), null);
});

test("changes to one object are sent as one", () => {
  const set = (object, more) => ({ change: "set", object, ...more });
  let list = joined([], set("a", { location: [1, 0, 0] }));
  list = joined(list, set("a", { location: [2, 0, 0], hidden: true }));
  assert.deepEqual(list, [set("a", { location: [2, 0, 0], hidden: true })]);
  list = joined(list, set("b", { hidden: true }));
  list = joined(list, set("a", { hidden: false }));
  assert.equal(list.length, 3);
  // After a new name the old one means nothing
  assert.equal(joined([set("a", { rename: "c" })], set("a", { hidden: true })).length, 2);
});

test("bytes come through as they were", () => {
  assert.deepEqual([...bytesOf(btoa("\x00\xff\x10"))], [0, 255, 16]);
});
