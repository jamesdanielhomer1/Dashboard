// Places in space. A matrix is a list of 16 numbers, column after column, as Blender and the
// graphics card have them. Up is Z, as in Blender.

const RADIANS = Math.PI / 180;

export const SAME = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

export const add = (a, b) => a.map((v, i) => v + b[i]);
export const minus = (a, b) => a.map((v, i) => v - b[i]);
export const times = (a, n) => a.map((v) => v * n);
export const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
export const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
export const unit = (a) => times(a, 1 / (Math.hypot(...a) || 1));

/** First b, then a. */
export function multiply(a, b) {
  const out = new Array(16);
  for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) out[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
  return out;
}

export const placeOf = (m) => [m[12], m[13], m[14]];
export const point = (m, [x, y, z]) => [0, 1, 2].map((i) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i]);
/** The same without the place: for directions. */
export const direction = (m, [x, y, z]) => [0, 1, 2].map((i) => m[i] * x + m[4 + i] * y + m[8 + i] * z);

/** The way back. Null for a matrix that makes things flat, such as with a scale of zero. */
export function invert(m) {
  const [x, y, z] = [m.slice(0, 3), m.slice(4, 7), m.slice(8, 11)];
  const [a, b, c] = [cross(y, z), cross(z, x), cross(x, y)];
  const size = dot(x, a);
  if (!(Math.abs(size) > 1e-18)) return null;
  const rows = [a, b, c].map((row) => times(row, 1 / size));
  const move = rows.map((row) => -dot(row, placeOf(m)));
  return [rows[0][0], rows[1][0], rows[2][0], 0, rows[0][1], rows[1][1], rows[2][1], 0, rows[0][2], rows[1][2], rows[2][2], 0, ...move, 1];
}

/** From a location, a rotation in degrees (around X, then Y, then Z) and a scale. */
export function compose(location, rotation, scale) {
  const [a, b, c] = rotation.map((v) => v * RADIANS);
  const [sa, ca, sb, cb, sc, cc] = [Math.sin(a), Math.cos(a), Math.sin(b), Math.cos(b), Math.sin(c), Math.cos(c)];
  const x = times([cb * cc, cb * sc, -sb], scale[0]);
  const y = times([sa * sb * cc - ca * sc, sa * sb * sc + ca * cc, sa * cb], scale[1]);
  const z = times([ca * sb * cc + sa * sc, ca * sb * sc - sa * cc, ca * cb], scale[2]);
  return [...x, 0, ...y, 0, ...z, 0, ...location, 1];
}

/** The rotation in degrees that `compose` would need for the directions of a matrix. */
export function rotationOf(m) {
  const [x, y, z] = [unit(m.slice(0, 3)), unit(m.slice(4, 7)), unit(m.slice(8, 11))];
  const flat = Math.hypot(x[0], x[1]);
  // Looking straight along an axis, one of the three turns is free
  const turns = flat > 1e-6 ? [Math.atan2(y[2], z[2]), Math.atan2(-x[2], flat), Math.atan2(x[1], x[0])] : [Math.atan2(-z[1], y[1]), Math.atan2(-x[2], flat), 0];
  return turns.map((v) => v / RADIANS);
}

/** The place and the directions of someone at `eye` who looks at `target`. */
export function lookAt(eye, target) {
  const z = unit(minus(eye, target));
  const side = cross([0, 0, 1], z);
  const x = Math.hypot(...side) > 1e-6 ? unit(side) : [1, 0, 0];
  return [...x, 0, ...cross(z, x), 0, ...z, 0, ...eye, 1];
}

/** What a view shows, for half its width and height one step away. */
export const perspective = (wide, high, near, far) => [1 / wide, 0, 0, 0, 0, 1 / high, 0, 0, 0, 0, -(far + near) / (far - near), -1, 0, 0, (-2 * far * near) / (far - near), 0];

/** The same for a camera without perspective. */
export const parallel = (wide, high, near, far) => [1 / wide, 0, 0, 0, 0, 1 / high, 0, 0, 0, 0, -2 / (far - near), 0, 0, 0, -(far + near) / (far - near), 1];

/** How far a ray goes before it meets a triangle, or null. */
export function hit(from, along, a, b, c) {
  const [e, f] = [minus(b, a), minus(c, a)];
  const p = cross(along, f);
  const size = dot(e, p);
  if (Math.abs(size) < 1e-14) return null;
  const t = minus(from, a);
  const u = dot(t, p) / size;
  if (u < 0 || u > 1) return null;
  const q = cross(t, e);
  const v = dot(along, q) / size;
  if (v < 0 || u + v > 1) return null;
  const far = dot(f, q) / size;
  return far > 1e-9 ? far : null;
}
