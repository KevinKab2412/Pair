# Pair

Pair is a macOS workspace for thinking through a problem, planning an implementation, and reviewing code with an AI agent. Open a repository or worktree in its own window and keep the discussion, source files, and review together.

- **Notes** support the Think, Plan, and Build stages. Press ⌘↵ in a note to send the text from the last Pair interaction to your cursor, or send the highlighted text when you have a selection. Pair replies beneath the passage. Use the Ask Pair button to type a separate question or request a nudge. Settings can require highlighting for that button. Click a file citation to jump to the cited lines.
- **Code review notes** turn a branch comparison into a walkthrough. Pair reads repository rules and traces downstream behavior at the selected revision. It shows blockers and should-fixes alongside the relevant diffs and asks before running a proposed test.
- **Projects** open from the directory launcher. The optional **Open a branch** workflow uses your configured V1 folder and its local `clone` script.

## Develop on macOS

Install the Xcode Command Line Tools, Git, Rust, and Bun. Install Pi and sign in to a model provider to use the AI features. Pair bundles its own Pi extension and reports its tested Pi version in the app. An authenticated GitHub CLI is optional and supplies PR metadata for code reviews.

```sh
bun install --frozen-lockfile
bun run tauri dev
```

Run the frontend, Pi extension, and Rust tests from the repository root:

```sh
bun run check
bun x vitest run
(cd pi-ext && bun test)
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

To build a macOS application bundle:

```sh
bun run tauri build --bundles app
```

The bundle is written to `src-tauri/target/release/bundle/macos/pair.app`. Pair stores notes and settings in its macOS application data directory. Pi manages model credentials separately.
