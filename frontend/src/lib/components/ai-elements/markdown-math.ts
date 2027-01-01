import type { StreamdownProps } from 'streamdown-svelte';
import { createMathPlugin, createMermaidPlugin } from 'streamdown-svelte/plugins';

type MermaidConfig = NonNullable<StreamdownProps['mermaidConfig']>;

import 'katex/dist/katex.min.css';

/**
 * KaTeX for `$...$` inline math and `$$...$$` display math, plus Mermaid for
 * ```mermaid fences. Mermaid loads lazily on the first diagram.
 */
export const markdownPlugins = {
  math: createMathPlugin({ singleDollarTextMath: true }),
  mermaid: createMermaidPlugin(),
};

/**
 * Mermaid config per color mode. Passed as Streamdown's `mermaidConfig`,
 * which wins over its built-in defaults (`useMaxWidth: true` would shrink a
 * wide diagram to fit the chat column, making the text unreadably small).
 */
export function mermaidConfig(dark: boolean): MermaidConfig {
  return {
    startOnLoad: false,
    securityLevel: 'strict',
    suppressErrorRendering: true,
    theme: dark ? 'dark' : 'neutral',
    fontFamily: 'Inter Variable, ui-sans-serif, system-ui, sans-serif',
    themeVariables: { fontSize: '15px' },
    flowchart: { useMaxWidth: false, htmlLabels: true, curve: 'basis', padding: 12 },
    sequence: { useMaxWidth: false },
    state: { useMaxWidth: false },
    er: { useMaxWidth: false },
  };
}

/**
 * Compact code blocks: language label and copy button share one header row
 * (the actions overlay the header and stay pinned while scrolling), and the
 * body drops prose's `pre` padding/margins. Merged onto streamdown's shadcn
 * theme with tailwind-merge, so these win.
 */
export const markdownTheme = {
  code: {
    base: 'my-3 gap-0 overflow-hidden rounded-lg p-0 not-prose',
    header: 'h-8 border-b border-border px-3',
    language: 'ml-0',
    actions: 'top-0 -mt-8 h-8 pr-1.5',
    buttons: 'gap-0.5 border-0 bg-transparent p-0 supports-[backdrop-filter]:bg-transparent',
    container: 'rounded-none border-0 px-3.5 py-3 text-[13px] leading-relaxed',
    pre: 'm-0 rounded-none p-0',
  },
};

/** Streamdown controls: copy/download on code, zoom + fullscreen on diagrams. */
export const markdownControls = {
  code: { copy: true, download: false },
  table: { copy: true, download: false, fullscreen: true },
  mermaid: { download: true, fullscreen: true, panZoom: true, mouseWheelZoom: false },
};

/**
 * Normalize model math so streamdown's tokenizer (marked + KaTeX) renders it.
 *
 * The tokenizer is strict, and models are not:
 * - display `$$` is only a block when it starts a block — after a blank line,
 *   with the opening `$$` alone on its line. `Text:\n$$\n…\n$$` (no blank
 *   line) or `$$\begin{pmatrix}…\n…$$` (content on the opening line, spanning
 *   lines) fall through to the inline rule, which forbids newlines, and show
 *   up as raw LaTeX.
 * - `\[…\]`, `\(…\)`, ```math / ```latex fences, and a bare
 *   `\begin{env}…\end{env}` are never math to the tokenizer.
 * - inline `$…$` that wraps across a line is not math either.
 *
 * Every display formula is rewritten to one canonical shape (blank line,
 * `$$`, body, `$$`, blank line) at the indentation of the line it started on,
 * so it still nests inside list items. Code spans and other fences are left
 * untouched.
 */
export function prepareMath(source: string): string {
  if (!source) return source;
  const fence = /^ {0,3}(`{3,}|~{3,})([^\n]*)\n([\s\S]*?)(\n {0,3}\1[ \t]*(?=\n|$)|$)/gm;
  let out = '';
  let last = 0;
  for (const match of source.matchAll(fence)) {
    const start = match.index ?? 0;
    out += rewriteMath(source.slice(last, start));
    const info = match[2].trim().toLowerCase();
    const closed = match[4] !== '';
    out += closed && MATH_FENCES.has(info) ? displayBlock(match[3], '') : match[0];
    last = start + match[0].length;
  }
  out += rewriteMath(source.slice(last));
  return out;
}

const MATH_FENCES = new Set(['math', 'latex', 'tex', 'katex']);
const LIST_MARKER = /^[ \t]*(?:[-*+]|\d+[.)])[ \t]+/;

/**
 * The canonical display block. `afterMarker`: the block opens a list item
 * (`1. $$…`), where a blank line would end the item — use a single newline.
 */
function displayBlock(body: string, indent: string, afterMarker = false): string {
  const lines = body
    .split('\n')
    .map((line) => line.trim())
    // A blank line would end the block early; KaTeX ignores them anyway.
    .filter((line) => line !== '');
  if (lines.length === 0) return '';
  const open = afterMarker ? '\n' : '\n\n';
  return `${open}${indent}$$\n${lines.map((line) => indent + line).join('\n')}\n${indent}$$\n\n`;
}

/** Indentation for a block that starts at `index`: the line's own indent, or
 *  the list item's content column when the line is a list item. */
function blockIndent(text: string, index: number): string {
  const lineStart = text.lastIndexOf('\n', index - 1) + 1;
  const line = text.slice(lineStart, index);
  const marker = LIST_MARKER.exec(line);
  if (marker) return ' '.repeat(marker[0].length);
  return /^[ \t]*/.exec(line)?.[0] ?? '';
}

// NUL-delimited stash tokens: they cannot occur in model output, so they
// survive the rewrites below untouched.
const token = (n: number) => `\u0000M${n}\u0000`;
const HAS_TOKEN = '\u0000M';
// oxlint-disable-next-line no-control-regex
const TOKEN_RE = /\u0000M(\d+)\u0000/g;

function rewriteMath(text: string): string {
  if (!text || (!text.includes('$') && !text.includes('\\'))) return text;
  const saved: string[] = [];
  const stash = (chunk: string) => {
    saved.push(chunk);
    return token(saved.length - 1);
  };

  // 1. Inline code spans are literal.
  let out = text.replace(/(`+)[^`\n][\s\S]*?\1(?!`)/g, (m) => stash(m));

  // 2. Display math in either spelling → canonical block (or inline-display).
  out = out.replace(
    /\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\]/g,
    (
      match: string,
      dollars: string | undefined,
      brackets: string | undefined,
      offset: number,
      whole: string,
    ) => {
      const body = (dollars ?? brackets ?? '').trim();
      if (!body) return match;
      const lineStart = whole.lastIndexOf('\n', offset - 1) + 1;
      const before = whole.slice(lineStart, offset);
      const end = offset + match.length;
      const lineEnd = whole.indexOf('\n', end);
      const after = whole.slice(end, lineEnd === -1 ? undefined : lineEnd);
      const multiline = body.includes('\n');
      const onlyMarker = LIST_MARKER.test(before) && before.replace(LIST_MARKER, '') === '';
      const ownLine = (before.trim() === '' || onlyMarker) && after.trim() === '';
      // One-line `$$x$$` mid-sentence is valid inline display math as is.
      if (!multiline && !ownLine) return stash(`$$${body}$$`);
      return stash(displayBlock(body, blockIndent(whole, offset), onlyMarker));
    },
  );

  // 3. Bare environments outside any delimiter.
  out = out.replace(
    /\\begin\{([A-Za-z*]+)\}[\s\S]*?\\end\{\1\}/g,
    (match: string, _env: string, offset: number, whole: string) => {
      const before = whole.slice(whole.lastIndexOf('\n', offset - 1) + 1, offset);
      const onlyMarker = LIST_MARKER.test(before) && before.replace(LIST_MARKER, '') === '';
      return stash(displayBlock(match, blockIndent(whole, offset), onlyMarker));
    },
  );

  // 4. Inline `\(…\)` → `$…$` on one line.
  out = out.replace(/\\\(([\s\S]+?)\\\)/g, (_m, body: string) => stash(`$${oneLine(body)}$`));

  // 5. Inline `$…$` wrapped across one line break: join it.
  out = out.replace(
    /(^|[^\\$])\$(?![$\s])([^$\n]+\n[^$\n]+?)(?<![\s\\])\$(?!\$|\d)/g,
    (_m, lead: string, body: string) => `${lead}${stash(`$${oneLine(body)}$`)}`,
  );

  // 6. `$ x $` → `$x$` (padded dollars are skipped by the tokenizer).
  out = out.replace(
    /(^|[^\\$])\$ +([^$\n]*?[^\s$]) +\$(?!\$)/g,
    (match: string, lead: string, body: string) =>
      /^[\d.,\s]+$/.test(body) ? match : `${lead}${stash(`$${body}$`)}`,
  );

  // Restore (a stashed block can hold an inline-code token).
  let restored = out;
  for (let i = 0; i < 4 && restored.includes(HAS_TOKEN); i++) {
    restored = restored.replace(TOKEN_RE, (_m, n: string) => saved[Number(n)] ?? '');
  }
  return restored.replace(/\n{3,}/g, '\n\n');
}

function oneLine(body: string): string {
  return body.replace(/\s*\n\s*/g, ' ').trim();
}
