import { expect, test } from "vitest";
import { buildPrompt, MAX_LISTED_FILES, modeOf } from "./prompts";
import { readHeader } from "$pi/policy";

test("thread-only asks are marked so the extension blocks changes", () => {
  expect(modeOf("passive")).toBe("thread");
  expect(modeOf("ask")).toBe("thread");
  expect(modeOf("continue")).toBe("thread");
  expect(modeOf("doit")).toBe("act");
  expect(modeOf("inline")).toBe("act");
});

test("the prompt carries header, stage, Tell line, note and selection, and the extension can read it", () => {
  const p = buildPrompt({ kind: "ask", stage: "plan", tell: "be terse", note: "# N\n\nbody", noteName: "n", selection: "body" });
  const { mode, text } = readHeader(p);
  expect(mode).toBe("thread");
  expect(text).toContain("Stage: PLAN");
  expect(text).toContain("standing instruction for this note: be terse");
  expect(text).toContain('<note name="n">\n# N\n\nbody\n</note>');
  expect(text).toContain("<selection>\nbody\n</selection>");
  expect(text).not.toContain("<request>");
});

test("an empty Tell line is left out", () => {
  expect(buildPrompt({ kind: "inline", stage: "build", tell: "  ", note: "", noteName: "n", request: "hi" })).not.toContain("standing instruction");
});

test("pair is told it can read the project, what is in it and which file is open", () => {
  const files = Array.from({ length: MAX_LISTED_FILES + 5 }, (_, i) => `src/f${i}.ts`);
  const p = buildPrompt({ kind: "ask", stage: "think", tell: "", note: "", noteName: "n", folder: "/w/proj", files, openFile: "src/basket.ts" });
  expect(p).toContain("working directory (/w/proj)");
  expect(p).toContain("never ask Kevin where the code is");
  expect(p).toContain("src/f0.ts");
  expect(p).not.toContain(`src/f${MAX_LISTED_FILES}.ts`);
  expect(p).toContain("… and 5 more");
  expect(p).toContain("Kevin has src/basket.ts open beside the note");
});

test("every reply follows the voice rules", () => {
  for (const kind of ["passive", "ask", "visualize", "doit", "inline"] as const) {
    const p = buildPrompt({ kind, stage: "build", tell: "", note: "", noteName: "n" });
    expect(p).toContain("Ask at most one question per reply");
    expect(p).toContain("name the file and line you read");
    expect(p).toContain("Keep an even tone");
  }
});

test("Ask Pair answers a typed question directly in every stage", () => {
  for (const stage of ["think", "plan", "build", "review"] as const) {
    const p = buildPrompt({ kind: "ask", stage, tell: "", note: "", noteName: "n", request: "  why is this slow?  " });
    const { mode, text } = readHeader(p);
    expect(mode).toBe("thread");
    expect(text).toContain("Answer directly");
    expect(text).toContain("<request>\nwhy is this slow?\n</request>");
    expect(text).not.toContain("Question first");
    expect(text).not.toContain("the single most useful nudge");
  }
});

test("Ask Pair gives a nudge when submitted with only a passage", () => {
  const p = buildPrompt({ kind: "ask", stage: "build", tell: "", note: "", noteName: "n", selection: "Use a loop.", request: "  " });
  const { mode, text } = readHeader(p);
  expect(mode).toBe("thread");
  expect(text).toContain("the single most useful nudge");
  expect(text).toContain("<selection>\nUse a loop.\n</selection>");
  expect(text).not.toContain("<request>");
  expect(text).not.toContain("Answer directly");
});

test("the writing shortcut treats the passage as the message and asks for a direct reply", () => {
  const p = buildPrompt({
    kind: "continue", stage: "think", tell: "", note: "Earlier context.\n\nHow would a form work?",
    noteName: "n", selection: "How would a form work?",
  });
  const { mode, text } = readHeader(p);
  expect(mode).toBe("thread");
  expect(text).toContain("Treat his writing as the message");
  expect(text).toContain("Answer its questions or requests directly");
  expect(text).toContain("<selection>\nHow would a form work?\n</selection>");
  expect(text).not.toContain("the single most useful nudge");
});

test("inline requests keep their stage-specific guidance", () => {
  for (const stage of ["think", "plan"] as const) {
    const p = buildPrompt({ kind: "inline", stage, tell: "", note: "", noteName: "n", request: "why is this slow?" });
    expect(p).toContain("Question first");
    expect(p).not.toContain("Answer directly");
  }
  const p = buildPrompt({ kind: "inline", stage: "build", tell: "", note: "", noteName: "n", request: "why is this slow?" });
  expect(p).toContain("Answer directly");
  expect(p).not.toContain("Question first");
});

test("action and passive prompts keep their own instructions", () => {
  for (const kind of ["doit", "visualize", "passive"] as const) {
    const p = buildPrompt({ kind, stage: "think", tell: "", note: "", noteName: "n" });
    expect(p).not.toContain("Question first");
    expect(p).not.toContain("Answer directly");
  }
});
