import type { ReactNode } from "react";

// GitHub release notes are markdown, but we only need the handful of things releases actually
// use: headings, bullet/numbered lists, paragraphs, bold, inline code, and links. Everything gets
// built as React elements, so nothing in the notes can inject HTML.

type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "list"; ordered: boolean; items: string[] }
  | { kind: "paragraph"; text: string };

function parseBlocks(markdown: string): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const flushParagraph = () => {
    if (paragraph.length) blocks.push({ kind: "paragraph", text: paragraph.join(" ") });
    paragraph = [];
  };
  for (const raw of markdown.split("\n")) {
    const line = raw.trim();
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    const bullet = /^[-*+]\s+(.*)$/.exec(line);
    const numbered = /^\d+[.)]\s+(.*)$/.exec(line);
    if (!line || /^(-{3,}|\*{3,}|_{3,})$/.test(line)) {
      flushParagraph();
    } else if (heading) {
      flushParagraph();
      blocks.push({ kind: "heading", level: heading[1].length, text: heading[2].replace(/\s+#+$/, "") });
    } else if (bullet || numbered) {
      flushParagraph();
      const ordered = Boolean(numbered);
      const text = (bullet ?? numbered)![1];
      const last = blocks[blocks.length - 1];
      if (last?.kind === "list" && last.ordered === ordered) last.items.push(text);
      else blocks.push({ kind: "list", ordered, items: [text] });
    } else {
      // A line right under a list item with no marker is that item wrapping onto the next line.
      const last = blocks[blocks.length - 1];
      if (!paragraph.length && last?.kind === "list" && /^\s/.test(raw)) last.items[last.items.length - 1] += ` ${line}`;
      else paragraph.push(line);
    }
  }
  flushParagraph();
  return blocks;
}

type OpenLink = (url: string) => void;

function Link({ href, onOpen, children }: { href: string; onOpen: OpenLink; children: ReactNode }) {
  return <a href={href} onClick={(event) => { event.preventDefault(); onOpen(href); }}>{children}</a>;
}

// GitHub's auto-generated notes end lines with full PR links. Show those as "#12" like GitHub does.
function linkLabel(url: string) {
  const pull = /^https:\/\/github\.com\/[^/]+\/[^/]+\/(?:pull|issues)\/(\d+)\/?$/.exec(url);
  return pull ? `#${pull[1]}` : url;
}

const inlinePattern = /(`[^`]+`)|(\*\*[^*]+\*\*|__[^_]+__)|\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)|(https?:\/\/[^\s<>()]+[^\s<>().,;:!?'"])/g;

function renderInline(text: string, onOpen: OpenLink): ReactNode[] {
  const nodes: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(inlinePattern)) {
    const index = match.index ?? 0;
    if (index > last) nodes.push(text.slice(last, index));
    const [whole, code, bold, linkText, linkUrl, bareUrl] = match;
    const key = `${index}`;
    if (code) nodes.push(<code key={key}>{code.slice(1, -1)}</code>);
    else if (bold) nodes.push(<strong key={key}>{renderInline(bold.slice(2, -2), onOpen)}</strong>);
    else if (linkText && linkUrl) nodes.push(<Link key={key} href={linkUrl} onOpen={onOpen}>{renderInline(linkText, onOpen)}</Link>);
    else if (bareUrl) nodes.push(<Link key={key} href={bareUrl} onOpen={onOpen}>{linkLabel(bareUrl)}</Link>);
    else nodes.push(whole);
    last = index + whole.length;
  }
  if (last < text.length) nodes.push(text.slice(last));
  return nodes;
}

export function ReleaseNotes({ notes, title, onOpenLink }: { notes: string; title: string; onOpenLink: OpenLink }) {
  const blocks = parseBlocks(notes);
  if (!blocks.length) return null;
  return <section className="release-notes" aria-label={title}>
    <h3>{title}</h3>
    <div className="release-notes-body">
      {blocks.map((block, index) => {
        if (block.kind === "heading") return <h4 key={index}>{renderInline(block.text, onOpenLink)}</h4>;
        if (block.kind === "paragraph") return <p key={index}>{renderInline(block.text, onOpenLink)}</p>;
        const items = block.items.map((item, i) => <li key={i}>{renderInline(item, onOpenLink)}</li>);
        return block.ordered ? <ol key={index}>{items}</ol> : <ul key={index}>{items}</ul>;
      })}
    </div>
  </section>;
}
