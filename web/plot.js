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

/** Room for the scale at the left. It grows with long labels. */
const LEFT = 38;
const RIGHT = 6;
const TOP = 10;
const BOTTOM = 22;

/** Makes a canvas as sharp as the screen and clears it. Gives [context, width, height]. */
function prepare(canvas) {
  const box = canvas.getBoundingClientRect();
  const scale = Math.max(1, devicePixelRatio || 1);
  const [width, height] = [Math.round(box.width), Math.round(box.height)];
  const g = canvas.getContext("2d");
  if (canvas.width !== width * scale || canvas.height !== height * scale) {
    canvas.width = width * scale;
    canvas.height = height * scale;
  }
  g.setTransform(scale, 0, 0, scale, 0, 0);
  g.clearRect(0, 0, width, height);
  return [g, width, height];
}

/** The ends of the scale of a small line, so that small changes show but noise does not fill it. */
export function smallScale(values, least = 0) {
  const [low, high] = [Math.min(...values), Math.max(...values)];
  const room = Math.max(high - low, least, high * 0.15, 1e-9);
  return [low - room * 0.25, low + room * 1.1];
}

/** A small line without a scale, on a tint. `least` is the smallest range that fills the height. */
export function spark(canvas, values, { colour = "--link", least = 0 } = {}) {
  if (!canvas.clientHeight) return;
  const [g, width, height] = prepare(canvas);
  if (values.length < 2) return;
  const [bottom, top] = smallScale(values, least);
  const y = (value) => height - 2 - ((value - bottom) / (top - bottom)) * (height - 4);
  g.beginPath();
  values.forEach((value, i) => g[i ? "lineTo" : "moveTo"]((i / (values.length - 1)) * width, y(value)));
  g.strokeStyle = g.fillStyle = getComputedStyle(canvas).getPropertyValue(colour).trim();
  g.lineWidth = 1.6;
  g.stroke();
  g.lineTo(width, height);
  g.lineTo(0, height);
  g.globalAlpha = 0.12;
  g.fill();
  g.globalAlpha = 1;
}

/**
 * Draws `series`, a list of { colour, points }, on a scale from `bottom` to `top`. `label` turns a value into the text beside a
 * line, and `time` turns a time into the text below. `cursor` is a time to mark, or null. Gives where the lines start,
 * for timeAt. `events` are { at, text, level } to mark, and `colours.levels` has a colour for each level.
 */
export function draw(canvas, { series, from, to, top, bottom = 0, gap, label, time, cursor, colours, events = [] }) {
  if (canvas.clientWidth < 60 || canvas.clientHeight < 50) return LEFT;
  const [g, width, height] = prepare(canvas);
  const floor = height - BOTTOM;
  const y = (value) => floor - ((Math.max(bottom, Math.min(value, top)) - bottom) / (top - bottom)) * (floor - TOP);

  g.font = `12px ${colours.font}`;
  g.textBaseline = "middle";
  g.lineWidth = 1;
  const lines = height > 150 ? 4 : 2;
  const values = Array.from({ length: lines + 1 }, (_, i) => bottom + ((top - bottom) * i) / lines);
  const left = Math.max(LEFT, ...values.map((value) => Math.ceil(g.measureText(label(value)).width) + 12));
  const x = (at) => left + ((at - from) / (to - from)) * (width - RIGHT - left);
  for (const value of values) {
    const at = Math.round(y(value)) + 0.5;
    g.strokeStyle = colours.line;
    g.beginPath();
    g.moveTo(left, at);
    g.lineTo(width - RIGHT, at);
    g.stroke();
    g.fillStyle = colours.muted;
    g.textAlign = "right";
    g.fillText(label(value), left - 7, at);
  }
  g.textAlign = "center";
  const times = Math.max(2, Math.min(6, Math.floor(width / 110)));
  for (let i = 0; i < times; i++) {
    const at = from + ((to - from) * (i + 0.5)) / times;
    g.fillText(time(at), x(at), height - 8);
  }

  for (const { at, level } of events) mark(g, Math.round(x(at)) + 0.5, floor, colours.levels[level] ?? colours.muted);

  g.save();
  g.beginPath();
  g.rect(left, 0, width - RIGHT - left, floor + 1);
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
  if (cursor === null || cursor < from || cursor > to) return left;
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
  const event = events.findLast(({ at }) => Math.abs(x(at) - x(cursor)) < 9);
  if (event) {
    const words = `${time(event.at)} ${event.text}`;
    const room = Math.min(g.measureText(words).width + 14, width - RIGHT - left);
    const start = Math.max(left, Math.min(x(event.at) - room / 2, width - RIGHT - room));
    g.fillStyle = colours.text;
    g.fillRect(start, TOP + 4, room, 21);
    g.fillStyle = colours.card;
    g.textAlign = "left";
    g.fillText(words, start + 7, TOP + 15, room - 14);
  }
  return left;
}

/** A dotted line with a small arrow at the top. */
function mark(g, x, floor, colour) {
  g.save();
  g.strokeStyle = g.fillStyle = colour;
  g.globalAlpha = 0.55;
  g.setLineDash([2, 3]);
  g.beginPath();
  g.moveTo(x, TOP);
  g.lineTo(x, floor);
  g.stroke();
  g.globalAlpha = 1;
  g.beginPath();
  g.moveTo(x - 4, TOP - 6);
  g.lineTo(x + 4, TOP - 6);
  g.lineTo(x, TOP + 1);
  g.fill();
  g.restore();
}

/** The time under a pointer `offset` pixels from the canvas's left edge. `left` is where the lines start. */
export function timeAt(offset, width, from, to, left = LEFT) {
  const share = (offset - left) / (width - RIGHT - left);
  return from + Math.max(0, Math.min(1, share)) * (to - from);
}
