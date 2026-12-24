// Draws line charts on a canvas.

/** The next round number at or above `value`, for the top of a scale. */
export function niceTop(value) {
  if (!(value > 0)) return 1;
  const power = 10 ** Math.floor(Math.log10(value));
  const step = [1, 2, 3, 4, 6, 8, 10].find((s) => value / power <= s + 1e-9) ?? 10;
  return step * power;
}

/** Splits points into runs without gaps. A missing value or a long silence is a gap. */
export function runs(points, longest) {
  const result = [];
  let run = [];
  for (const point of points) {
    const last = run.at(-1);
    if (point[1] === null || (last && point[0] - last[0] > longest)) {
      if (run.length) result.push(run);
      run = [];
    }
    if (point[1] !== null) run.push(point);
  }
  if (run.length) result.push(run);
  return result;
}

/** The point closest to time `at`, or undefined if none is within `reach`. */
export function nearest(points, at, reach) {
  let best;
  for (const point of points) {
    if (point[1] === null) continue;
    if (!best || Math.abs(point[0] - at) < Math.abs(best[0] - at)) best = point;
  }
  return best && Math.abs(best[0] - at) <= reach ? best : undefined;
}

const LEFT = 46;
const RIGHT = 8;
const TOP = 10;
const BOTTOM = 22;

/**
 * Draws `series`, a list of { colour, points }, on a scale from `bottom` to `top`. `label` turns a value into the text beside a
 * line, and `time` turns a time into the text below. `cursor` is a time to mark, or null.
 */
export function draw(canvas, { series, from, to, top, bottom = 0, gap, label, time, cursor, colours }) {
  const box = canvas.getBoundingClientRect();
  const scale = Math.max(1, devicePixelRatio || 1);
  const [width, height] = [Math.round(box.width), Math.round(box.height)];
  if (width < 60 || height < 50) return;
  if (canvas.width !== width * scale || canvas.height !== height * scale) {
    canvas.width = width * scale;
    canvas.height = height * scale;
  }
  const g = canvas.getContext("2d");
  g.setTransform(scale, 0, 0, scale, 0, 0);
  g.clearRect(0, 0, width, height);
  const floor = height - BOTTOM;
  const x = (at) => LEFT + ((at - from) / (to - from)) * (width - RIGHT - LEFT);
  const y = (value) => floor - ((Math.max(bottom, Math.min(value, top)) - bottom) / (top - bottom)) * (floor - TOP);

  g.font = `12px ${colours.font}`;
  g.textBaseline = "middle";
  g.lineWidth = 1;
  const lines = height > 150 ? 4 : 2;
  for (let i = 0; i <= lines; i++) {
    const value = bottom + ((top - bottom) * i) / lines;
    const at = Math.round(y(value)) + 0.5;
    g.strokeStyle = colours.line;
    g.beginPath();
    g.moveTo(LEFT, at);
    g.lineTo(width - RIGHT, at);
    g.stroke();
    g.fillStyle = colours.muted;
    g.textAlign = "right";
    g.fillText(label(value), LEFT - 7, at);
  }
  g.textAlign = "center";
  const times = Math.max(2, Math.min(6, Math.floor(width / 110)));
  for (let i = 0; i < times; i++) {
    const at = from + ((to - from) * (i + 0.5)) / times;
    g.fillText(time(at), x(at), height - 8);
  }

  g.save();
  g.beginPath();
  g.rect(LEFT, 0, width - RIGHT - LEFT, floor + 1);
  g.clip();
  g.lineWidth = 2;
  g.lineJoin = "round";
  for (const { colour, points } of series) {
    g.strokeStyle = colour;
    g.fillStyle = colour;
    for (const run of runs(points, gap)) {
      g.beginPath();
      if (run.length === 1) {
        g.arc(x(run[0][0]), y(run[0][1]), 1.5, 0, 7);
        g.fill();
        continue;
      }
      run.forEach(([at, value], i) => {
        if (i) g.lineTo(x(at), y(value));
        else g.moveTo(x(at), y(value));
      });
      g.stroke();
    }
  }
  g.restore();
  if (cursor === null || cursor < from || cursor > to) return;
  g.strokeStyle = colours.text;
  g.lineWidth = 1;
  g.beginPath();
  g.moveTo(x(cursor), TOP);
  g.lineTo(x(cursor), floor);
  g.stroke();
  for (const { colour, points } of series) {
    const point = nearest(points, cursor, gap);
    if (!point) continue;
    g.fillStyle = colour;
    g.beginPath();
    g.arc(x(point[0]), y(point[1]), 3.5, 0, 7);
    g.fill();
  }
}

/** The time under a pointer `offset` pixels from the canvas's left edge. */
export function timeAt(offset, width, from, to) {
  const share = (offset - LEFT) / (width - RIGHT - LEFT);
  return from + Math.max(0, Math.min(1, share)) * (to - from);
}
