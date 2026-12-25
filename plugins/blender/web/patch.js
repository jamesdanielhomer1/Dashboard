// Draws again without disturbing what is on the page: an element that is still the same stays,
// with its focus, its scroll place and the text someone has selected.

const keyOf = (node) => node.dataset?.key;

/** Makes the children of `el` the same as `nodes`, changing only what differs. */
export function patch(el, ...nodes) {
  const wanted = nodes.flat(3).filter((node) => node !== null && node !== undefined && node !== false);
  const byKey = new Map([...el.children].filter(keyOf).map((child) => [keyOf(child), child]));
  let at = el.firstChild;
  for (const item of wanted) {
    const node = item instanceof Node ? item : document.createTextNode(item);
    const key = keyOf(node);
    if (key && byKey.has(key) && byKey.get(key) !== at) at = el.insertBefore(byKey.get(key), at);
    if (at && at !== node && alike(at, node)) {
      same(at, node);
      at = at.nextSibling;
    } else if (at === node) at = at.nextSibling;
    else el.insertBefore(node, at);
  }
  while (at) {
    const next = at.nextSibling;
    at.remove();
    at = next;
  }
}

const alike = (a, b) => a.nodeName === b.nodeName && keyOf(a) === keyOf(b);

function same(old, node) {
  const { value, checked } = node;
  if (!old.isEqualNode(node)) change(old, node);
  // What someone types stays in a field until they leave it. Then it shows what is known
  if (value === undefined || old === document.activeElement || !/^(INPUT|SELECT|TEXTAREA)$/.test(old.nodeName)) return;
  if (old.type === "checkbox") old.checked = checked;
  else if (old.value !== value) old.value = value;
}

function change(old, node) {
  if (old.nodeType === Node.TEXT_NODE) {
    old.data = node.data;
    return;
  }
  for (const { name } of [...old.attributes]) if (!node.hasAttribute(name)) old.removeAttribute(name);
  for (const { name, value } of node.attributes) if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  patch(old, [...node.childNodes]);
}
