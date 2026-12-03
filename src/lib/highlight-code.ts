import hljs from "highlight.js/lib/common";

/** Highlight.js escapes the source before adding markup for its syntax tokens. */
export function highlightCode(source: string, hint: string, guess = false): string {
  const language = hint === "svelte" ? "xml" : hint;
  try {
    if (hljs.getLanguage(language)) return hljs.highlight(source, { language }).value;
    if (guess) return hljs.highlightAuto(source).value;
  } catch {
    // Fall back to escaped plain text if a grammar fails.
  }
  return hljs.highlight(source, { language: "plaintext" }).value;
}
