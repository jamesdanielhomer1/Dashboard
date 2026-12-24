// The scene that the program sends: where its things are, what is under the pointer. No page
// elements here, so `node --test` can check it. src/job.py writes the scene; `write_scene`
// there says what is in it.

import { SAME, add, compose, cross, direction, hit, invert, lookAt, minus, multiply, placeOf, point, rotationOf, times, unit } from "./math.js";

/** Bytes for one corner: three numbers for its place, one byte each for its direction. */
export const CORNER = 8;

/** Text of the program to bytes. */
export function bytesOf(text) {
  const raw = atob(text);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

/** An object with what was changed on the page and is not saved yet. */
export const withDraft = (object, drafts) => ({ ...object, ...drafts.get(object.name) });

/** The moment of the movement that is nearest to a frame. */
export function momentAt(movement, frame) {
  let best = 0;
  movement.frames.forEach((at, i) => {
    if (Math.abs(at - frame) < Math.abs(movement.frames[best] - frame)) best = i;
  });
  return best;
}

/**
 * Where every object is: a Map from its name to { world, moved }. `moved` brings the things
 * that Blender told about to their new place, `null` if they stay.
 */
export function placesOf(scene, drafts, frame) {
  const objects = new Map(scene.objects.map((object) => [object.name, object]));
  const tracks = scene.movement && frame !== scene.frames.now ? scene.movement : null;
  const moment = tracks && momentAt(tracks, frame);
  const places = new Map();
  const find = (name, depth = 0) => {
    if (places.has(name)) return places.get(name);
    const object = objects.get(name);
    if (!object || depth > 64) return { world: SAME, moved: null };
    const parent = object.parent ? find(object.parent, depth + 1).moved : null;
    const draft = drafts.get(name);
    const track = tracks?.tracks[name];
    let world = parent ? multiply(parent, object.world) : object.world;
    if (draft && (draft.location || draft.rotation || draft.scale)) {
      const now = withDraft(object, drafts);
      world = multiply(object.base, compose(now.location, now.rotation, now.scale));
      if (parent) world = multiply(parent, world);
    } else if (track) world = track[moment];
    const back = world === object.world ? null : invert(object.world);
    const place = { world, moved: back && multiply(world, back) };
    places.set(name, place);
    return place;
  };
  for (const name of objects.keys()) find(name);
  return places;
}

/** Whether the page shows an object, with what was changed and is not saved yet. */
export const isHidden = (object, drafts) => withDraft(object, drafts).hidden === true;

/** The box around everything that is shown: { low, high }, or null for nothing. */
export function boxOf(scene) {
  let low = [Infinity, Infinity, Infinity];
  let high = [-Infinity, -Infinity, -Infinity];
  for (const [mesh, , place] of scene.shown) {
    const { low: from, size } = scene.meshes[mesh];
    for (let i = 0; i < 8; i++) {
      const corner = point(place, [from[0] + (i & 1 ? size[0] : 0), from[1] + (i & 2 ? size[1] : 0), from[2] + (i & 4 ? size[2] : 0)]);
      low = low.map((v, k) => Math.min(v, corner[k]));
      high = high.map((v, k) => Math.max(v, corner[k]));
    }
  }
  return low[0] <= high[0] ? { low, high } : null;
}

/** The corners of the triangles of a mesh, in its own space. */
export function cornerReader(mesh, shapes) {
  const data = new DataView(shapes.buffer, shapes.byteOffset, shapes.byteLength);
  return (corner) => [0, 1, 2].map((i) => mesh.low[i] + (data.getUint16(mesh.from + corner * CORNER + i * 2, true) / 65535) * mesh.size[i]);
}

/** Whether a ray meets the box around a mesh. */
function meetsBox(from, along, low, size) {
  let [near, far] = [0, Infinity];
  for (let i = 0; i < 3; i++) {
    const [a, b] = [(low[i] - from[i]) / along[i], (low[i] + size[i] - from[i]) / along[i]];
    if (Number.isNaN(a) || Number.isNaN(b)) continue;
    near = Math.max(near, Math.min(a, b));
    far = Math.min(far, Math.max(a, b));
  }
  return near <= far * (1 + 1e-6) + 1e-9;
}

/** The name of the nearest object that a ray meets, or null. */
export function pick(scene, shapes, places, drafts, from, along) {
  const hidden = new Set(scene.objects.filter((object) => isHidden(object, drafts)).map((object) => object.name));
  let [best, name] = [Infinity, null];
  for (const [number, owner, place] of scene.shown) {
    if (hidden.has(owner)) continue;
    const moved = places.get(owner)?.moved;
    const back = invert(moved ? multiply(moved, place) : place);
    if (!back) continue;
    // The direction keeps its length, so that distances of all objects can be compared
    const [start, way] = [point(back, from), direction(back, along)];
    const mesh = scene.meshes[number];
    if (!meetsBox(start, way, mesh.low, mesh.size)) continue;
    const corner = cornerReader(mesh, shapes);
    for (let i = 0; i < mesh.count; i += 3) {
      const far = hit(start, way, corner(i), corner(i + 1), corner(i + 2));
      if (far !== null && far < best) [best, name] = [far, owner];
    }
  }
  return name;
}

// ---------------------------------------------------------------- looking around

/** Half of what is seen one step away: a little more than with a lens of 50 mm, the usual one. */
const HIGH = 0.24;
const WIDE = 0.36;
/** The part of the view that the picture of the camera fills. */
const FRAME = 0.9;

/** Someone who looks at `target` from a distance. Angles in radians. */
export const eyeOf = ({ target, turn, tilt, far }) => add(target, [far * Math.cos(tilt) * Math.sin(turn), -far * Math.cos(tilt) * Math.cos(turn), far * Math.sin(tilt)]);

export const matrixOf = (look) => lookAt(eyeOf(look), look.target);

/** Half the width and height that is seen one step away, in a view of this shape. */
export const lensOf = (shape) => (shape > WIDE / HIGH ? [HIGH * shape, HIGH] : [WIDE, WIDE / shape]);

/** A first look at a scene: from its camera, or else at everything from the front. */
export function firstLook(scene) {
  const box = boxOf(scene) ?? { low: [-3, -3, -1], high: [3, 3, 1] };
  const middle = times(add(box.low, box.high), 0.5);
  const size = Math.max(Math.hypot(...minus(box.high, box.low)), 0.01);
  const camera = scene.objects.find((object) => object.name === scene.camera);
  if (camera) {
    const eye = placeOf(camera.world);
    const ahead = times(unit(camera.world.slice(8, 11)), -1);
    const way = minus(middle, eye);
    const far = way[0] * ahead[0] + way[1] * ahead[1] + way[2] * ahead[2];
    if (far > 0.01) return { target: add(eye, times(ahead, far)), far, turn: Math.atan2(-ahead[0], ahead[1]), tilt: Math.asin(Math.max(-1, Math.min(1, -ahead[2]))) };
  }
  return { target: middle, far: (size / 2 / HIGH) * 1.15, turn: 0.7, tilt: 0.45 };
}

/** Half the width and height for the view through a camera, and its picture inside of that. */
export function cameraLens(camera, [width, height], shape) {
  const half = camera.flat ? camera.width / 2 : camera.sensor / 2 / camera.lens;
  const picture = width >= height ? [half, (half * height) / width] : [(half * width) / height, half];
  const high = shape > width / height ? picture[1] / FRAME : picture[0] / FRAME / shape;
  const all = [high * shape, high];
  return { all, part: [picture[0] / all[0], picture[1] / all[1]] };
}

/** The location and rotation that put an object where the view is. */
export function toView(object, look, parentMoved) {
  const base = parentMoved ? multiply(parentMoved, object.base) : object.base;
  const back = invert(base);
  if (!back) return null;
  const place = multiply(back, matrixOf(look));
  return { location: placeOf(place).map(rounded), rotation: rotationOf(place).map(rounded) };
}

/** A new location for an object that is moved through the world. */
export function movedBy(object, way) {
  const back = invert(object.base);
  return back ? add(object.location, direction(back, way)).map(rounded) : object.location;
}

/** Where a ray meets a plane, or null if it goes along it or away from it. */
export function onPlane(from, along, through, facing) {
  const into = along[0] * facing[0] + along[1] * facing[1] + along[2] * facing[2];
  if (Math.abs(into) < 1e-6) return null;
  const way = minus(through, from);
  const far = (way[0] * facing[0] + way[1] * facing[1] + way[2] * facing[2]) / into;
  return far > 0 ? add(from, times(along, far)) : null;
}

/** The plane that stands upright and faces someone: things go up and down on it. */
export const upright = (along) => {
  const flat = [along[0], along[1], 0];
  return Math.hypot(...flat) > 1e-6 ? unit(flat) : unit(cross([1, 0, 0], [0, 0, 1]));
};

export const rounded = (n) => Math.round(n * 1e4) / 1e4 + 0;

/** Puts another change behind what waits to be sent. Changes to one object become one. */
export function joined(waiting, change) {
  const last = waiting.at(-1);
  if (last?.change === "set" && change.change === "set" && last.object === change.object && !last.rename) return [...waiting.slice(0, -1), { ...last, ...change }];
  return [...waiting, change];
}
