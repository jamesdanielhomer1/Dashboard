// Reads the text of an answer: which lines are paragraphs, lists or code. No page elements
// here, so `node --test` can check it.

const FENCE = /^\s*(`{3,}|~{3,})\s*([\w+#.-]*)/;
const ITEM = /^\s*(?:([-*+])|(\d+)[.)])\s+(.*)$/;

/** Blocks of { kind: paragraph | heading | quote | list | code, … } */
export function read(text) {
  const blocks = [];
  let fence = null;
  let broken = true;
  const last = () => blocks[blocks.length - 1];
  for (const line of text.split("\n")) {
    if (fence) {
      if (line.trim().startsWith(fence.mark) && !line.trim().slice(fence.mark.length).trim()) fence = null;
      else fence.block.text += (fence.block.text ? "\n" : "") + line;
      continue;
    }
    const opens = line.match(FENCE);
    if (opens) {
      blocks.push({ kind: "code", language: opens[2], text: "" });
      fence = { mark: opens[1], block: last() };
      broken = true;
      continue;
    }
    if (!line.trim()) {
      broken = true;
      continue;
    }
    const item = line.match(ITEM);
    const heading = line.match(/^#{1,6}\s+(.*?)\s*#*$/);
    if (item) {
      const numbered = item[2] !== undefined;
      if (last()?.kind !== "list" || last().numbered !== numbered) blocks.push({ kind: "list", numbered, items: [] });
      last().items.push(item[3]);
    } else if (heading) {
      blocks.push({ kind: "heading", text: heading[1] });
    } else if (/^\s*[-*_]{3,}\s*$/.test(line)) {
      broken = true;
      continue;
    } else if (line.startsWith("|")) {
      // A table stays as it was written, with letters of one width
      if (last()?.kind === "code" && last().table && !broken) last().text += `\n${line}`;
      else blocks.push({ kind: "code", language: "Table", table: true, text: line });
    } else if (line.startsWith(">")) {
      const words = line.replace(/^>\s?/, "");
      if (last()?.kind === "quote" && !broken) last().text += ` ${words}`;
      else blocks.push({ kind: "quote", text: words });
    } else if (!broken && last()?.kind === "paragraph") last().text += `\n${line}`;
    else if (last()?.kind === "list" && (/^\s/.test(line) || !broken)) last().items.push(`${last().items.pop()} ${line.trim()}`);
    else blocks.push({ kind: "paragraph", text: line });
    broken = false;
  }
  return blocks;
}

/** Parts of { kind: text | code | strong | step, text }. A mark of an unknown step is dropped. */
export function inline(text, steps = []) {
  const parts = [];
  const add = (kind, words) => {
    const last = parts[parts.length - 1];
    if (!words) return;
    if (kind === "text" && last?.kind === "text") last.text += words;
    else parts.push({ kind, text: words });
  };
  // Links are shown with their address: the page may not open other pages
  const plain = (words) => words.replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g, (_, name, url) => (name === url ? url : `${name} (${url})`));
  for (const piece of text.split(/(`[^`]+`|\*\*[^*]+\*\*|\[s\d+\])/)) {
    if (piece.length > 2 && piece[0] === "`") add("code", piece.slice(1, -1));
    else if (piece.length > 4 && piece.startsWith("**")) add("strong", piece.slice(2, -2));
    else if (/^\[s\d+\]$/.test(piece)) steps.includes(piece.slice(1, -1)) && add("step", piece.slice(1, -1));
    else add("text", plain(piece));
  }
  return parts;
}
