import { expect, test } from "vitest";
import { highlightCode } from "./highlight-code";
import { replyBlocks } from "./reply-blocks";

test("keeps prose and code separate without losing code whitespace", () => {
  const code = '<Form action="/checkout">\n  <label>Color</label>\n\n  <input name="color" />\n</Form>';
  const reply = ['See `src/checkout.svelte:4`.', "", "```svelte", code, "```", "", "This submits the form."].join("\n");
  expect(replyBlocks(reply)).toEqual([
    { kind: "paragraph", text: 'See `src/checkout.svelte:4`.' },
    { kind: "code", language: "svelte", text: code },
    { kind: "paragraph", text: "This submits the form." },
  ]);
});

test("renders an unfinished streamed fence as code and keeps fences inside it", () => {
  expect(replyBlocks(["An example:", "````markdown", "```ts", "const count = 1;", "```"].join("\n"))).toEqual([
    { kind: "paragraph", text: "An example:" },
    { kind: "code", language: "markdown", text: "```ts\nconst count = 1;\n```" },
  ]);
  expect(replyBlocks("~~~\nplain text\n~~~")).toEqual([{ kind: "code", language: "", text: "plain text" }]);
});

test("highlights Svelte markup and scripts with escaped source", () => {
  const source = '<script lang="ts">\n  const color = "red";\n</script>';
  const code = document.createElement("code");
  code.innerHTML = highlightCode(source, "svelte");
  expect(code.textContent).toBe(source);
  expect(code.querySelector("script")).toBeNull();
  expect(code.querySelector(".hljs-name")?.textContent).toBe("script");
  expect(code.querySelector(".hljs-keyword")?.textContent).toBe("const");
});

test("unknown languages fall back to escaped plain text", () => {
  const source = '<img src=x onerror="alert(1)">';
  const code = document.createElement("code");
  code.innerHTML = highlightCode(source, "unknown-language");
  expect(code.textContent).toBe(source);
  expect(code.children).toHaveLength(0);
});
