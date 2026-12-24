// The screen of a terminal, as plain data: what a shell writes goes in, and rows of letters
// with their colours come out. It understands what xterm does as far as shells, editors and
// tools such as less, htop and vim need it. Drawing it is up to tiles/terminal/tile.js.

const KEPT = 2000;
const PLAIN = Object.freeze({ fg: null, bg: null, bold: false, dim: false, italic: false, under: false, inverse: false, struck: false, hidden: false });

/** Lines and corners, as programs draw boxes with the letters j to x. */
const BOXES = Object.fromEntries([..."`afgjklmnopqrstuvwxyz{|}~"].map((letter, i) => [letter, [..."◆▒°±┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·"][i]]));

/** How many places a letter takes: 0, 1 or 2. */
export function widthOf(letter) {
  const code = letter.codePointAt(0);
  if (code < 0x300) return 1;
  if (/^[\p{Mn}\p{Me}\u200b-\u200f\ufe00-\ufe0f]$/u.test(letter)) return 0;
  const wide =
    (code >= 0x1100 && code <= 0x115f) ||
    (code >= 0x2e80 && code <= 0xa4cf && code !== 0x303f) ||
    (code >= 0xac00 && code <= 0xd7a3) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xfe30 && code <= 0xfe6f) ||
    (code >= 0xff00 && code <= 0xff60) ||
    (code >= 0xffe0 && code <= 0xffe6) ||
    (code >= 0x1f300 && code <= 0x1faff) ||
    (code >= 0x20000 && code <= 0x3fffd);
  return wide ? 2 : 1;
}

const clamp = (n, least, most) => Math.max(least, Math.min(most, n));

export class Screen {
  /** `reply(text)` sends an answer to the shell, for the few questions that programs ask. */
  constructor(columns, rows, reply = () => {}) {
    this.columns = columns;
    this.rows = rows;
    this.reply = reply;
    this.state = "text";
    this.reset();
  }

  reset() {
    this.style = PLAIN;
    this.x = 0;
    this.y = 0;
    /** Set after the last column was filled: the next letter goes to a new line. */
    this.full = false;
    this.top = 0;
    this.bottom = this.rows - 1;
    this.lines = Array.from({ length: this.rows }, () => this.blank());
    /** Lines that scrolled away, and how many ever did. */
    this.history = [];
    this.scrolled = 0;
    this.other = null;
    this.saved = { x: 0, y: 0, style: PLAIN, boxes: false };
    this.cursor = true;
    this.wraps = true;
    this.origin = false;
    this.insert = false;
    this.arrows = false;
    this.brackets = false;
    this.title = "";
    this.bells = 0;
    this.sets = [false, false];
    this.set = 0;
    this.tabs = null;
    this.last = " ";
  }

  blank() {
    const line = Array.from({ length: this.columns }, () => this.empty());
    line.changed = true;
    return line;
  }

  empty() {
    // Erased places keep the background colour, as in xterm.
    return { c: " ", s: this.style.bg === null ? PLAIN : { ...PLAIN, bg: this.style.bg } };
  }

  /** Takes text from the shell. */
  write(text) {
    for (const letter of text) this[this.state](letter);
  }

  /* ----- one letter at a time; `state` is the name of the method that takes the next ----- */

  text(letter) {
    if (letter >= " " && letter !== "\x7f") {
      if (letter < "\x80" || letter > "\x9f") this.put(this.sets[this.set] ? (BOXES[letter] ?? letter) : letter);
      return;
    }
    if (letter === "\x1b") this.state = "escape";
    else if (letter === "\r") this.go(0, this.y);
    else if (letter === "\n" || letter === "\v" || letter === "\f") this.down();
    else if (letter === "\b") this.go(this.x - 1, this.y);
    else if (letter === "\t") this.tab(1);
    else if (letter === "\x07") this.bells++;
    else if (letter === "\x0e") this.set = 1;
    else if (letter === "\x0f") this.set = 0;
  }

  escape(letter) {
    this.state = "text";
    if (letter === "[") {
      this.numbers = "";
      this.state = "sequence";
    } else if (letter === "]") {
      this.words = "";
      this.state = "words_";
    } else if ("PX^_".includes(letter)) this.state = "skipped";
    else if (letter === "(") this.state = "first";
    else if (letter === ")") this.state = "second";
    else if ("*+-./#% ".includes(letter)) this.state = "one";
    else if (letter === "7") this.save();
    else if (letter === "8") this.restore();
    else if (letter === "D") this.down();
    else if (letter === "E") (this.go(0, this.y), this.down());
    else if (letter === "M") this.up();
    else if (letter === "H") this.stops().add(this.x);
    else if (letter === "c") this.reset();
  }

  first(letter) {
    this.sets[0] = letter === "0";
    this.state = "text";
  }

  second(letter) {
    this.sets[1] = letter === "0";
    this.state = "text";
  }

  one() {
    this.state = "text";
  }

  skipped(letter) {
    if (letter === "\x1b") this.state = "ending";
    else if (letter === "\x07") this.state = "text";
  }

  ending(letter) {
    this.state = "text";
    if (letter !== "\\") this.escape(letter);
  }

  /** The name of the window, and other words that end with a bell or ESC \. */
  words_(letter) {
    if (letter === "\x07" || letter === "\x1b") {
      const [, kind, words] = /^(\d+);(.*)$/s.exec(this.words) ?? [];
      if (kind === "0" || kind === "2") this.title = words.slice(0, 200);
      this.state = letter === "\x1b" ? "ending" : "text";
    } else if (this.words.length < 4096) this.words += letter;
  }

  sequence(letter) {
    if (letter < "@") {
      if (letter === "\x1b") this.state = "escape";
      else if (letter < " ") {
        this.text(letter);
        if (this.state === "text") this.state = "sequence";
      } else if (this.numbers.length < 200) this.numbers += letter;
      return;
    }
    this.state = "text";
    const [, mark, list, between] = /^([<=>?]?)([\d;:]*)(.*)$/s.exec(this.numbers);
    const all = list.split(";").map((n) => (n === "" ? null : n));
    const n = (i = 0, usual = 1) => clamp(Number.parseInt(all[i] ?? usual, 10) || usual, 0, 9999);
    if (between) {
      if (between === "!" && letter === "p") this.soft();
      return;
    }
    if (mark === "?") {
      if (letter === "h" || letter === "l") for (const one of all) this.mode(Number(one), letter === "h");
      return;
    }
    if (mark) return;
    const act = {
      A: () => this.go(this.x, Math.max(this.y - n(), this.y >= this.top ? this.top : 0)),
      B: () => this.go(this.x, Math.min(this.y + n(), this.y <= this.bottom ? this.bottom : this.rows - 1)),
      C: () => this.go(this.x + n(), this.y),
      D: () => this.go(this.x - n(), this.y),
      E: () => this.go(0, this.y + n()),
      F: () => this.go(0, this.y - n()),
      G: () => this.go(n() - 1, this.y),
      H: () => this.go(n(1) - 1, n(0) - 1 + (this.origin ? this.top : 0)),
      I: () => this.tab(n()),
      J: () => this.erase(n(0, 0)),
      K: () => this.eraseLine(n(0, 0)),
      L: () => this.inLines(() => this.scroll(-n(), this.y)),
      M: () => this.inLines(() => this.scroll(n(), this.y)),
      P: () => this.change((line) => line.splice(this.x, n()), true),
      S: () => this.scroll(n()),
      T: () => this.scroll(-n()),
      X: () => this.change((line) => line.fill(this.empty(), this.x, this.x + n())),
      Z: () => this.tab(-n()),
      "@": () => this.change((line) => line.splice(this.x, 0, ...Array.from({ length: Math.min(n(), this.columns) }, () => this.empty()))),
      b: () => {
        for (let i = Math.min(n(), this.columns * this.rows); i > 0; i--) this.put(this.last);
      },
      c: () => this.reply("\x1b[?1;2c"),
      d: () => this.go(this.x, n() - 1 + (this.origin ? this.top : 0)),
      g: () => (n(0, 0) === 3 ? this.stops().clear() : this.stops().delete(this.x)),
      h: () => all.includes("4") && (this.insert = true),
      l: () => all.includes("4") && (this.insert = false),
      m: () => this.paint(list),
      n: () => (n(0, 0) === 6 ? this.reply(`\x1b[${this.y + 1};${this.x + 1}R`) : n(0, 0) === 5 && this.reply("\x1b[0n")),
      r: () => this.region(n(0) - 1, n(1, this.rows) - 1),
      s: () => this.save(),
      u: () => this.restore(),
    };
    act.a = act.C;
    act.e = act.B;
    act.f = act.H;
    act["`"] = act.G;
    act[letter]?.();
  }

  /* ----- moving ----- */

  go(x, y) {
    this.full = false;
    this.x = clamp(x, 0, this.columns - 1);
    this.y = clamp(y, 0, this.rows - 1);
  }

  /** To the next line. At the end of the part that scrolls, everything moves up. */
  down() {
    this.full = false;
    if (this.y === this.bottom) this.scroll(1);
    else if (this.y < this.rows - 1) this.y++;
  }

  up() {
    this.full = false;
    if (this.y === this.top) this.scroll(-1);
    else if (this.y > 0) this.y--;
  }

  stops() {
    this.tabs ??= new Set(Array.from({ length: 125 }, (_, i) => i * 8));
    return this.tabs;
  }

  tab(count) {
    const step = Math.sign(count);
    let x = this.x;
    for (let left = Math.min(Math.abs(count), this.columns); left > 0; left--) {
      do x += step;
      while (x > 0 && x < this.columns - 1 && !this.stops().has(x));
    }
    this.go(x, this.y);
  }

  region(top, bottom) {
    this.top = clamp(top, 0, this.rows - 1);
    this.bottom = clamp(bottom, 0, this.rows - 1);
    if (this.top >= this.bottom) [this.top, this.bottom] = [0, this.rows - 1];
    this.go(0, this.origin ? this.top : 0);
  }

  save() {
    this.saved = { x: this.x, y: this.y, style: this.style, boxes: this.sets[0], origin: this.origin };
  }

  restore() {
    this.go(this.saved.x, this.saved.y);
    this.style = this.saved.style;
    this.sets[0] = this.saved.boxes;
    this.origin = this.saved.origin ?? false;
  }

  /* ----- changing ----- */

  put(letter) {
    const wide = widthOf(letter);
    if (wide === 0) {
      // An accent belongs to the letter before it.
      const x = this.full ? this.x : this.x - 1;
      const line = this.lines[this.y];
      const at = line[x]?.c === "" ? x - 1 : x;
      if (line[at] && line[at].c.length < 12) line[at] = { ...line[at], c: line[at].c + letter };
      line.changed = true;
      return;
    }
    if (this.full || this.x + wide > this.columns) {
      if (this.wraps) {
        this.go(0, this.y);
        this.lines[this.y].goesOn = true;
        this.down();
      } else this.x = this.columns - wide;
    }
    const line = this.lines[this.y];
    if (this.insert) line.splice(this.x, 0, ...Array.from({ length: wide }, () => this.empty()));
    // Half of a wide letter cannot stay.
    if (line[this.x]?.c === "" && this.x > 0) line[this.x - 1] = this.empty();
    if (line[this.x + wide]?.c === "") line[this.x + wide] = this.empty();
    line[this.x] = { c: letter, s: this.style };
    if (wide === 2) line[this.x + 1] = { c: "", s: this.style };
    line.length = this.columns;
    line.changed = true;
    this.last = letter;
    if (this.x + wide >= this.columns) {
      this.x = this.columns - 1;
      this.full = true;
    } else {
      this.x += wide;
      this.full = false;
    }
  }

  /** Changes the line with the cursor, and makes it as long as it was. */
  change(how) {
    const line = this.lines[this.y];
    how(line);
    line.length = Math.min(line.length, this.columns);
    while (line.length < this.columns) line.push(this.empty());
    line.changed = true;
    this.full = false;
  }

  inLines(how) {
    if (this.y >= this.top && this.y <= this.bottom) how();
  }

  /** Moves lines up, or down if `count` is negative. */
  scroll(count, top = this.top) {
    const height = this.bottom - top + 1;
    for (let left = Math.min(Math.abs(count), height); left > 0; left--) {
      if (count > 0) {
        const [gone] = this.lines.splice(top, 1);
        this.lines.splice(this.bottom, 0, this.blank());
        if (top === 0 && !this.other) this.keep(gone);
      } else {
        this.lines.splice(this.bottom, 1);
        this.lines.splice(top, 0, this.blank());
      }
    }
  }

  keep(line) {
    this.history.push(line);
    this.scrolled++;
    if (this.history.length > KEPT + 500) this.history.splice(0, this.history.length - KEPT);
  }

  erase(what) {
    if (what === 3) {
      this.history = [];
      return;
    }
    const [from, to] = what === 0 ? [this.y + 1, this.rows] : what === 1 ? [0, this.y] : [0, this.rows];
    for (let y = from; y < to; y++) this.lines[y] = this.blank();
    if (what < 2) this.eraseLine(what);
  }

  eraseLine(what) {
    const [from, to] = [[this.x, this.columns], [0, this.x + 1], [0, this.columns]][what] ?? [0, 0];
    this.change((line) => line.fill(this.empty(), from, to));
  }

  /* ----- how it looks and behaves ----- */

  paint(list) {
    const codes = (list || "0").split(";").flatMap((one) => (one.includes(":") ? [one.split(":").map(Number)] : [Number(one)]));
    const style = { ...this.style };
    /** 38;5;N and 38;2;R;G;B, also with colons. */
    const colour = (rest) => {
      if (rest[0] === 5) return [clamp(rest[1] ?? 0, 0, 255), 2];
      if (rest[0] === 2) return [`#${rest.slice(1, 4).map((n) => clamp(n || 0, 0, 255).toString(16).padStart(2, "0")).join("")}`, 4];
      return [null, 1];
    };
    for (let i = 0; i < codes.length; i++) {
      const code = codes[i];
      if (Array.isArray(code)) {
        const [kind, ...rest] = code;
        const plain = rest[0] === 2 && rest.length > 4 ? [2, ...rest.slice(2)] : rest;
        if (kind === 38) style.fg = colour(plain)[0];
        else if (kind === 48) style.bg = colour(plain)[0];
        else if (kind === 4) style.under = rest[0] !== 0;
      } else if (code === 0) Object.assign(style, PLAIN);
      else if (code === 1) style.bold = true;
      else if (code === 2) style.dim = true;
      else if (code === 3) style.italic = true;
      else if (code === 4 || code === 21) style.under = true;
      else if (code === 7) style.inverse = true;
      else if (code === 8) style.hidden = true;
      else if (code === 9) style.struck = true;
      else if (code === 22) style.bold = style.dim = false;
      else if (code === 23) style.italic = false;
      else if (code === 24) style.under = false;
      else if (code === 27) style.inverse = false;
      else if (code === 28) style.hidden = false;
      else if (code === 29) style.struck = false;
      else if (code >= 30 && code <= 37) style.fg = code - 30;
      else if (code === 39) style.fg = null;
      else if (code >= 40 && code <= 47) style.bg = code - 40;
      else if (code === 49) style.bg = null;
      else if (code >= 90 && code <= 97) style.fg = code - 82;
      else if (code >= 100 && code <= 107) style.bg = code - 92;
      else if (code === 38 || code === 48) {
        const [value, used] = colour(codes.slice(i + 1));
        style[code === 38 ? "fg" : "bg"] = value;
        i += used;
      }
    }
    this.style = Object.keys(PLAIN).every((name) => style[name] === PLAIN[name]) ? PLAIN : style;
  }

  mode(which, on) {
    if (which === 1) this.arrows = on;
    else if (which === 6) (this.origin = on), this.go(0, on ? this.top : 0);
    else if (which === 7) this.wraps = on;
    else if (which === 25) this.cursor = on;
    else if (which === 2004) this.brackets = on;
    else if (which === 1048) on ? this.save() : this.restore();
    else if (which === 47 || which === 1047 || which === 1049) this.swap(on, which === 1049);
  }

  /** Editors draw on a screen of their own, and leave the first one as it was. */
  swap(on, cursor) {
    if (on === Boolean(this.other)) return;
    if (on) {
      if (cursor) this.save();
      this.other = { lines: this.lines, saved: this.saved };
      this.lines = Array.from({ length: this.rows }, () => this.blank());
    } else {
      this.lines = this.other.lines;
      this.saved = this.other.saved;
      this.other = null;
      this.fit(this.lines);
      if (cursor) this.restore();
      for (const line of this.lines) line.changed = true;
    }
    [this.top, this.bottom] = [0, this.rows - 1];
  }

  soft() {
    this.style = PLAIN;
    this.cursor = this.wraps = true;
    this.origin = this.insert = this.arrows = this.brackets = false;
    [this.top, this.bottom] = [0, this.rows - 1];
  }

  /** Makes a list of lines as many and as long as the screen. */
  fit(lines) {
    for (const line of lines) {
      if (line.length !== this.columns) {
        line.length = Math.min(line.length, this.columns);
        while (line.length < this.columns) line.push({ c: " ", s: PLAIN });
        line.changed = true;
      }
    }
    while (lines.length < this.rows) lines.push(this.blank());
    lines.length = this.rows;
  }

  resize(columns, rows) {
    if (columns === this.columns && rows === this.rows) return;
    this.columns = columns;
    // With fewer rows, the line with the cursor stays in sight.
    const over = this.y - (rows - 1);
    if (over > 0) {
      const gone = this.lines.splice(0, over);
      if (!this.other) gone.forEach((line) => this.keep(line));
      this.y -= over;
    }
    // The same for the screen that waits under an editor.
    const under = this.other && this.other.saved.y - (rows - 1);
    if (under > 0) {
      this.other.lines.splice(0, under).forEach((line) => this.keep(line));
      this.other.saved.y -= under;
    }
    this.rows = rows;
    this.fit(this.lines);
    [this.top, this.bottom] = [0, rows - 1];
    this.go(this.x, this.y);
  }
}

/** A line as pieces with one look each: [{ text, style }]. `at` marks the place of the cursor. */
export function piecesOf(line, at = -1) {
  const pieces = [];
  // Spaces at the end only matter with a colour or the cursor.
  let end = line.length;
  while (end > 0 && end - 1 !== at && line[end - 1].c === " " && line[end - 1].s === PLAIN) end--;
  for (let x = 0; x < end; x++) {
    const { c, s } = line[x];
    if (c === "" && x !== at) continue;
    const last = pieces.at(-1);
    if (last && x !== at && !last.cursor && last.style === s) last.text += c;
    else pieces.push({ text: c, style: s, cursor: x === at });
  }
  return pieces;
}

/** What a key sends to the shell, or null if it is not for the shell. */
export function bytesOf(event, screen) {
  const { key, ctrlKey: ctrl, altKey: alt, shiftKey: shift, metaKey: meta } = event;
  if (meta) return null;
  const more = 1 + (shift ? 1 : 0) + (alt ? 2 : 0) + (ctrl ? 4 : 0);
  const arrows = { ArrowUp: "A", ArrowDown: "B", ArrowRight: "C", ArrowLeft: "D", Home: "H", End: "F" };
  if (arrows[key]) return more > 1 ? `\x1b[1;${more}${arrows[key]}` : `\x1b${screen.arrows ? "O" : "["}${arrows[key]}`;
  const numbered = { Insert: 2, Delete: 3, PageUp: 5, PageDown: 6, F5: 15, F6: 17, F7: 18, F8: 19, F9: 20, F10: 21, F11: 23, F12: 24 };
  if (numbered[key]) return `\x1b[${numbered[key]}${more > 1 ? `;${more}` : ""}~`;
  const first = { F1: "P", F2: "Q", F3: "R", F4: "S" };
  if (first[key]) return more > 1 ? `\x1b[1;${more}${first[key]}` : `\x1bO${first[key]}`;
  const before = alt ? "\x1b" : "";
  if (key === "Enter") return `${before}\r`;
  if (key === "Backspace") return before + (ctrl ? "\b" : "\x7f");
  if (key === "Tab") return shift ? "\x1b[Z" : "\t";
  if (key === "Escape") return "\x1b";
  if (key.length !== 1) return null;
  if (ctrl && !alt) {
    if (key === " " || key === "@") return "\0";
    if (/^[a-z[\\\]^_]$/i.test(key)) return String.fromCharCode(key.toUpperCase().charCodeAt(0) & 31);
    return key === "/" ? "\x1f" : null;
  }
  // AltGr counts as both, and only makes another letter.
  if (alt && !ctrl) return `\x1b${key}`;
  return null;
}
