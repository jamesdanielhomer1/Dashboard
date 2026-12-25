// Draws the scene with the graphics card of the person's own computer. It is a light copy to
// look at and to click in: the real picture comes from Blender. Only this file knows WebGL.

import { SAME, invert, minus, multiply, perspective, parallel, placeOf, point } from "./math.js";
import { CORNER, boxOf, isHidden, withDraft } from "./model.js";

const SHAPES = [
  `#version 300 es
  uniform mat4 view, place;
  uniform mat3 turn;
  uniform vec3 low, size;
  layout(location = 0) in vec3 at;
  layout(location = 1) in vec2 fold;
  out vec3 normal, seen;
  void main() {
    vec2 f = fold * 2.0 - 1.0;
    vec3 n = vec3(f, 1.0 - abs(f.x) - abs(f.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(n.yx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.y < 0.0 ? -1.0 : 1.0);
    vec4 world = place * vec4(low + at * size, 1.0);
    normal = turn * n;
    seen = world.xyz;
    gl_Position = view * world;
  }`,
  `#version 300 es
  precision highp float;
  uniform vec3 color, eye, sky;
  uniform float glow, metal, rough, chosen, plain;
  uniform vec3 mark;
  in vec3 normal, seen;
  out vec4 pixel;
  void main() {
    vec3 to = normalize(eye - seen);
    vec3 n = normalize(normal);
    if (dot(n, to) < 0.0) n = -n;
    // A light from above left that turns with nothing, a soft one from the eye, and the sky
    vec3 sun = normalize(vec3(-0.45, -0.6, 0.85));
    float light = 0.42 * max(dot(n, sun), 0.0) + 0.12 * max(dot(n, to), 0.0) + 0.14 + 0.06 * n.z;
    float shine = pow(max(dot(n, normalize(sun + to)), 0.0), mix(90.0, 6.0, rough)) * mix(0.35, 0.03, rough);
    vec3 lit = color * light * mix(1.0, 0.75, metal) + mix(vec3(1.0), color, metal) * shine + sky * color * 0.2 + color * min(glow, 1.5);
    lit = mix(lit, color, plain);
    vec3 shown = mix(lit * 12.92, 1.055 * pow(max(lit, 0.0), vec3(1.0 / 2.4)) - 0.055, step(0.0031308, lit));
    pixel = vec4(mix(shown, mark, chosen), 1.0);
  }`,
];
const LINES = [
  `#version 300 es
  uniform mat4 view, place;
  layout(location = 0) in vec3 at;
  void main() { gl_Position = view * place * vec4(at, 1.0); gl_PointSize = 6.0; }`,
  `#version 300 es
  precision mediump float;
  uniform vec4 color;
  out vec4 pixel;
  void main() { pixel = vec4(color.rgb * color.a, color.a); }`,
];

const box = (() => {
  const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => [i & 1, (i >> 1) & 1, i >> 2]);
  return corners.flatMap((a, i) => [1, 2, 4].filter((bit) => !(i & bit)).flatMap((bit) => [a, corners[i | bit]]));
})();
const ring = (at) => Array.from({ length: 24 }, (_, i) => [i, i + 1].map((k) => at(Math.cos((k * Math.PI) / 12), Math.sin((k * Math.PI) / 12)))).flat();
const lines = {
  box,
  /** A light: three circles around its place. */
  light: [...ring((a, b) => [a, b, 0]), ...ring((a, b) => [a, 0, b]), ...ring((a, b) => [0, a, b])],
  empty: [[-1, 0, 0], [1, 0, 0], [0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1]],
  /** What a camera sees, from its lens to a picture one step ahead. The top has a mark. */
  camera: (() => {
    const [a, b, c, d] = [[-1, -1, -1], [1, -1, -1], [1, 1, -1], [-1, 1, -1]];
    const o = [0, 0, 0];
    return [o, a, o, b, o, c, o, d, a, b, b, c, c, d, d, a, [-0.4, 1.15, -1], [0.4, 1.15, -1], [0.4, 1.15, -1], [0, 1.6, -1], [0, 1.6, -1], [-0.4, 1.15, -1]];
  })(),
};

/** A round number that fits a few times in a size: 1, 2, 5, 10 … so that the grid means something. */
function stepFor(size) {
  const ten = 10 ** Math.floor(Math.log10(Math.max(size / 3, 1e-6)));
  return ten * ([5, 2].find((n) => ten * n <= size / 3) ?? 1);
}

/** Throws if the browser has no WebGL 2. The page works without a view then. */
export function makeViewer(canvas, redraw) {
  const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
  if (!gl) throw new Error("This browser cannot show 3D here.");
  let tools = null;
  let scene = null;
  let shapes = null;
  let meshes = [];

  function program([vertex, pixel]) {
    const made = gl.createProgram();
    for (const [kind, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, pixel]]) {
      const shader = gl.createShader(kind);
      gl.shaderSource(shader, text);
      gl.compileShader(shader);
      gl.attachShader(made, shader);
    }
    gl.linkProgram(made);
    if (!gl.getProgramParameter(made, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error("The graphics card of this computer cannot draw the scene.");
    const places = new Map();
    const at = (name) => places.get(name) ?? places.set(name, gl.getUniformLocation(made, name)).get(name);
    return {
      use: () => gl.useProgram(made),
      matrix: (name, m) => gl.uniformMatrix4fv(at(name), false, m),
      turn: (name, m) => gl.uniformMatrix3fv(at(name), false, m),
      three: (name, v) => gl.uniform3fv(at(name), v),
      four: (name, v) => gl.uniform4fv(at(name), v),
      one: (name, v) => gl.uniform1f(at(name), v),
    };
  }

  function buffer(points) {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(points.flat()), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    return { vao, count: points.length };
  }

  function prepare() {
    tools = { shape: program(SHAPES), line: program(LINES), grid: null };
    for (const [name, points] of Object.entries(lines)) tools[name] = buffer(points);
    if (scene) load();
  }

  function forget() {
    for (const { vao, data, edges } of meshes) {
      gl.deleteVertexArray(vao);
      gl.deleteBuffer(data);
      if (edges) gl.deleteBuffer(edges);
    }
    meshes = [];
  }

  function load() {
    forget();
    meshes = scene.meshes.map(({ from, count }) => {
      const vao = gl.createVertexArray();
      const data = gl.createBuffer();
      gl.bindVertexArray(vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, data);
      gl.bufferData(gl.ARRAY_BUFFER, shapes.subarray(from, from + count * CORNER), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.UNSIGNED_SHORT, true, CORNER, 0);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 2, gl.UNSIGNED_BYTE, true, CORNER, 6);
      return { vao, data, edges: null };
    });
    const size = boxOf(scene);
    makeGrid(size ? Math.max(...size.high.map((v, i) => v - size.low[i])) : 10);
  }

  /** The edges of the triangles, made only when someone wants to see them. */
  function edgesOf(mesh, count) {
    if (mesh.edges) return;
    const all = new Uint32Array(count * 2);
    for (let i = 0; i < count; i += 3) all.set([i, i + 1, i + 1, i + 2, i + 2, i], i * 2);
    mesh.edges = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, mesh.edges);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, all, gl.STATIC_DRAW);
  }

  function makeGrid(size) {
    const step = stepFor(size);
    const half = Math.ceil(size / step) * step;
    const points = [];
    for (let v = -half; v <= half + step / 2; v += step) points.push([v, -half, 0], [v, half, 0], [-half, v, 0], [half, v, 0]);
    if (tools.grid) gl.deleteVertexArray(tools.grid.vao);
    tools.grid = buffer(points);
  }

  function drawLines(what, place, color) {
    tools.line.matrix("place", place);
    tools.line.four("color", color);
    gl.bindVertexArray(what.vao);
    gl.drawArrays(gl.LINES, 0, what.count);
  }

  /**
   * Draws everything. `eye` is the matrix of who looks, `lens` half the width and height one
   * step away. `colors`: ground, grid, mark, things.
   */
  function draw({ eye, lens, flat, far, places, drafts, chosen, wire, through, colors }) {
    if (!tools || gl.isContextLost()) return null;
    const ratio = Math.min(devicePixelRatio || 1, 2);
    const [width, height] = [Math.round(canvas.clientWidth * ratio), Math.round(canvas.clientHeight * ratio)];
    if (!width || !height) return null;
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    const [near, end] = [far / 500, far * 200];
    const view = multiply(flat ? parallel(...lens, -end, end) : perspective(...lens, near, end), invert(eye) ?? SAME);
    gl.viewport(0, 0, width, height);
    gl.clearColor(...colors.ground, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

    if (scene) drawShapes({ view, eye, places, drafts, chosen, wire, colors });
    // The lines let what is behind them through, so they come last
    tools.line.use();
    tools.line.matrix("view", view);
    if (tools.grid && !through) drawLines(tools.grid, SAME, colors.grid);
    if (scene) drawThings({ eye: placeOf(eye), places, drafts, chosen, far, through, colors });
    return view;
  }

  function drawShapes({ view, eye, places, drafts, chosen, wire, colors }) {
    const { shape } = tools;
    const hidden = new Set(scene.objects.filter((object) => isHidden(object, drafts)).map((object) => object.name));
    // A new colour of an object is the colour of its material, so all that have it change
    const fresh = new Map(scene.objects.filter((object) => drafts.has(object.name)).map((object) => [withDraft(object, drafts).material, drafts.get(object.name)]));
    shape.use();
    shape.matrix("view", view);
    shape.three("eye", placeOf(eye));
    shape.three("sky", scene.world);
    shape.three("mark", colors.mark);
    for (const [number, owner, at] of scene.shown) {
      if (hidden.has(owner)) continue;
      const moved = places.get(owner)?.moved;
      const place = moved ? multiply(moved, at) : at;
      const mesh = scene.meshes[number];
      const m = invert(place) ?? SAME;
      shape.matrix("place", place);
      shape.turn("turn", [m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]]);
      shape.three("low", mesh.low);
      shape.three("size", mesh.size);
      shape.one("chosen", owner === chosen ? (wire ? 1 : 0.22) : 0);
      shape.one("plain", wire ? 1 : 0);
      gl.bindVertexArray(meshes[number].vao);
      if (wire) edgesOf(meshes[number], mesh.count);
      for (const [first, count, name] of mesh.parts) {
        const material = { color: [0.8, 0.8, 0.8], metallic: 0, roughness: 0.5, glow: 0, ...scene.materials[name], ...(name && fresh.get(name)) };
        shape.three("color", wire ? colors.lines : material.color);
        shape.one("glow", material.glow);
        shape.one("metal", material.metallic);
        shape.one("rough", material.roughness);
        if (wire) gl.drawElements(gl.LINES, count * 2, gl.UNSIGNED_INT, first * 8);
        else gl.drawArrays(gl.TRIANGLES, first, count);
      }
    }
  }

  /** Lights, cameras and empties have no shape, so they get a sign, except right before the eye. */
  function drawThings({ eye, places, drafts, chosen, far, through, colors }) {
    const size = far * 0.03;
    for (const object of scene.objects) {
      if (isHidden(object, drafts)) continue;
      const world = places.get(object.name)?.world ?? object.world;
      const color = object.name === chosen ? [...colors.mark, 1] : colors.things;
      const at = placeOf(world);
      if (object.type === "light" || object.type === "empty") drawLines(tools[object.type], [size, 0, 0, 0, 0, size, 0, 0, 0, 0, size, 0, ...at, 1], color);
      else if (object.type === "camera" && !through && Math.hypot(...minus(at, eye)) > size * 5) {
        const [w, h] = scene.render.size;
        const wide = size * 2;
        const axis = (from, n) => {
          const long = Math.hypot(world[from], world[from + 1], world[from + 2]) || 1;
          return [world[from] / long, world[from + 1] / long, world[from + 2] / long].map((v) => v * n).concat(0);
        };
        drawLines(tools.camera, [...axis(0, wide), ...axis(4, (wide * h) / w), ...axis(8, wide * 2), ...at, 1], color);
      }
    }
    // A box around what is chosen, also through other things
    gl.disable(gl.DEPTH_TEST);
    for (const [number, owner, at] of scene.shown) {
      if (owner !== chosen) continue;
      const { low, size: wide } = scene.meshes[number];
      const moved = places.get(owner)?.moved;
      const fit = [wide[0], 0, 0, 0, 0, wide[1], 0, 0, 0, 0, wide[2], 0, ...low, 1];
      drawLines(tools.box, multiply(moved ? multiply(moved, at) : at, fit), [...colors.mark, 1]);
      break;
    }
  }

  canvas.addEventListener("webglcontextlost", (event) => {
    event.preventDefault();
    tools = null;
    meshes = [];
  });
  canvas.addEventListener("webglcontextrestored", () => {
    prepare();
    redraw();
  });
  prepare();
  return {
    draw,
    show(newScene, newShapes) {
      scene = newScene;
      shapes = newShapes;
      if (!tools) return;
      if (scene) load();
      else forget();
    },
  };
}

/** Where a place in the world is on the canvas, from 0 to 1, or null if it is behind. */
export function onScreen(view, at) {
  const w = view[3] * at[0] + view[7] * at[1] + view[11] * at[2] + view[15];
  if (w <= 0) return null;
  const [x, y] = point(view, at);
  return [(x / w + 1) / 2, (1 - y / w) / 2];
}
