/**
 * Find-in-document helpers shared by the PDF, Word, and text previews:
 * mark query terms, locate a cited passage, and scroll the best target into
 * the middle of the preview's own scroll box.
 *
 * Passage matching compares letters and digits only (lowercased), so it
 * survives what extraction does to whitespace, hyphenation, and line breaks —
 * PDF text layers in particular split words across spans unpredictably.
 */

const STOPWORDS = new Set(
  (
    'a an and are as at be but by can do does for from has have how i if in into is it its ' +
    'me my no not of on or our so than that the their them then there these they this to ' +
    'was we were what when where which who why will with you your'
  ).split(' '),
);

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/**
 * Terms worth marking: ≥2 chars, stopwords dropped (unless that leaves
 * nothing), deduped, longest first so the alternation prefers whole words.
 */
export function queryTerms(query: string): string[] {
  const words = query
    .split(/\s+/)
    .map((t) => t.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, ''))
    .filter((t) => t.length >= 2);
  const meaningful = words.filter((t) => !STOPWORDS.has(t.toLowerCase()));
  const chosen = meaningful.length > 0 ? meaningful : words;
  const seen = new Set<string>();
  return chosen
    .filter((t) => {
      const key = t.toLowerCase();
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    })
    .sort((a, b) => b.length - a.length);
}

export function termPattern(terms: string[]): RegExp | null {
  if (terms.length === 0) return null;
  return new RegExp(`(${terms.map(escapeRegExp).join('|')})`, 'giu');
}

function textNodes(root: Node): Text[] {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.closest('script,style')
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  return nodes;
}

/** Remove marks added by {@link markTerms} and passage focus. */
export function clearMarks(root: HTMLElement) {
  for (const mark of root.querySelectorAll('mark[data-hl]')) {
    const parent = mark.parentNode;
    if (!parent) continue;
    parent.replaceChild(document.createTextNode(mark.textContent ?? ''), mark);
    parent.normalize();
  }
  for (const el of root.querySelectorAll('[data-focus]')) el.removeAttribute('data-focus');
}

/** Wrap every term occurrence in `<mark data-hl>`; returns marks in document order. */
export function markTerms(root: HTMLElement, terms: string[]): HTMLElement[] {
  const pattern = termPattern(terms);
  if (!pattern) return [];
  for (const node of textNodes(root)) {
    const text = node.textContent ?? '';
    pattern.lastIndex = 0;
    if (!pattern.test(text)) continue;
    pattern.lastIndex = 0;
    const frag = document.createDocumentFragment();
    let last = 0;
    for (const m of text.matchAll(pattern)) {
      const idx = m.index ?? 0;
      if (idx > last) frag.appendChild(document.createTextNode(text.slice(last, idx)));
      const mark = document.createElement('mark');
      mark.dataset.hl = '1';
      mark.textContent = m[0];
      frag.appendChild(mark);
      last = idx + m[0].length;
    }
    if (last < text.length) frag.appendChild(document.createTextNode(text.slice(last)));
    node.parentNode?.replaceChild(frag, node);
  }
  return Array.from(root.querySelectorAll<HTMLElement>('mark[data-hl]'));
}

/** Letters and digits only, lowercased: the comparison key for passages. */
export function searchKey(text: string): string {
  return text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '');
}

/** Anchors to try, in order: start, then windows through the passage. */
function anchors(passage: string): string[] {
  const key = searchKey(passage);
  if (key.length < 12) return key ? [key] : [];
  const size = Math.min(48, key.length);
  const out = [key.slice(0, size)];
  // Windows through the rest: a chunk can start mid-sentence on a previous
  // page, or the first words may be a running header the layer splits.
  const step = Math.max(24, Math.floor((key.length - size) / 8));
  for (let at = step; at + 24 <= key.length && out.length < 10; at += step) {
    out.push(key.slice(at, at + Math.min(size, 36)));
  }
  return out;
}

/** True when the passage (or a good piece of it) occurs in `text`. */
export function containsPassage(text: string, passage: string): boolean {
  const hay = searchKey(text);
  return anchors(passage).some((a) => hay.includes(a));
}

/**
 * Locate the passage in the DOM. Returns the elements that hold the matched
 * text (to tint) or null. Marks inside are fine: they are part of the text.
 */
export function findPassage(root: HTMLElement, passage: string): HTMLElement[] | null {
  if (!passage.trim()) return null;
  const nodes = textNodes(root);
  // Keyed text plus, per key char, the node it came from.
  let key = '';
  const owner: number[] = [];
  nodes.forEach((node, i) => {
    const part = searchKey(node.textContent ?? '');
    key += part;
    for (let j = 0; j < part.length; j++) owner.push(i);
  });
  for (const anchor of anchors(passage)) {
    const at = key.indexOf(anchor);
    if (at === -1) continue;
    // Extend over the whole passage when it continues past the anchor.
    const full = searchKey(passage);
    const startInFull = full.indexOf(anchor);
    const from = Math.max(0, at - Math.max(0, startInFull));
    const to = Math.min(owner.length - 1, from + full.length - 1);
    const els = new Set<HTMLElement>();
    for (let k = from; k <= to; k++) {
      const parent = nodes[owner[k]]?.parentElement;
      const el = parent?.tagName === 'MARK' ? parent.parentElement : parent;
      if (el && el !== root) els.add(el);
    }
    const list = Array.from(els);
    return list.length > 0 ? list : null;
  }
  return null;
}

/** Tint the passage's elements. */
export function focusPassage(els: HTMLElement[]) {
  for (const el of els) el.setAttribute('data-focus', '1');
}

/**
 * Scroll `target` to the middle of `container` (both axes), without moving
 * any outer scroll parents the way `scrollIntoView` would.
 */
export function scrollToCenter(
  container: HTMLElement,
  target: Element,
  behavior: ScrollBehavior = 'smooth',
) {
  const box = container.getBoundingClientRect();
  const rect = target.getBoundingClientRect();
  const top = container.scrollTop + (rect.top - box.top) - (box.height / 2 - rect.height / 2);
  const overflowsX = container.scrollWidth > container.clientWidth + 1;
  const left = overflowsX
    ? container.scrollLeft + (rect.left - box.left) - (box.width / 2 - rect.width / 2)
    : container.scrollLeft;
  container.scrollTo({ top: Math.max(0, top), left: Math.max(0, left), behavior });
}

/**
 * Where to land: the first term mark inside the cited passage, else the
 * passage itself, else the first mark of the most specific (longest) term,
 * else the first mark.
 */
export function pickTarget(
  marks: HTMLElement[],
  passageEls: HTMLElement[] | null,
  terms: string[],
): HTMLElement | null {
  if (passageEls && passageEls.length > 0) {
    const inPassage = marks.find((m) => passageEls.some((el) => el.contains(m)));
    return inPassage ?? passageEls[0];
  }
  if (marks.length === 0) return null;
  for (const term of terms) {
    const lower = term.toLowerCase();
    const hit = marks.find((m) => (m.textContent ?? '').toLowerCase() === lower);
    if (hit) return hit;
  }
  return marks[0];
}

/** Flash the landing target so the eye finds it after the scroll. */
export function pulse(el: HTMLElement) {
  el.removeAttribute('data-pulse');
  // Restart the animation.
  void el.offsetWidth;
  el.setAttribute('data-pulse', '1');
  setTimeout(() => el.removeAttribute('data-pulse'), 1600);
}
