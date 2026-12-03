import { lexer, type Tokens } from "marked";

type ReplyBlock =
  | { kind: "paragraph"; text: string }
  | { kind: "code"; text: string; language: string };

/** Only fences change how a reply is rendered. The rest stays plain text. */
export function replyBlocks(source: string): ReplyBlock[] {
  const blocks: ReplyBlock[] = [];
  let prose = "";
  const flushProse = () => {
    for (const paragraph of prose.split(/\n{2,}/)) {
      const text = paragraph.trim();
      if (text) blocks.push({ kind: "paragraph", text });
    }
    prose = "";
  };

  for (const token of lexer(source)) {
    if (token.type !== "code" || token.codeBlockStyle === "indented") {
      prose += token.raw;
      continue;
    }
    const { text, lang } = token as Tokens.Code;
    flushProse();
    blocks.push({ kind: "code", text, language: lang?.trim().split(/\s+/)[0]?.toLowerCase() ?? "" });
  }
  flushProse();
  return blocks;
}
