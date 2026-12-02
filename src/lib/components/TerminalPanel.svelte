<script lang="ts">
  import { onMount, tick } from "svelte";
  import { ask } from "@tauri-apps/plugin-dialog";
  import type { Terminal } from "@xterm/xterm";
  import type { FitAddon } from "@xterm/addon-fit";
  import "@xterm/xterm/css/xterm.css";
  import { terminalApi } from "$lib/terminal";

  type Session = {
    key: number;
    name: string;
    id: number | null;
    terminal?: Terminal;
    fit?: FitAddon;
    busy: boolean;
    ended: boolean;
    disposed: boolean;
    message: string;
  };

  let {
    folder,
    open = $bindable(false),
    running = $bindable<string | null>(null),
    onHide,
  }: {
    folder: string;
    open?: boolean;
    running?: string | null;
    onHide: () => void;
  } = $props();

  let panel: HTMLElement;
  let sessions = $state<Session[]>([]);
  let activeKey = $state(0);
  let active = $derived(sessions.find((session) => session.key === activeKey));
  let nextKey = 0;
  let windowHeight = $state(820);
  let height = $state(246);
  let maxHeight = $derived(Math.max(150, windowHeight - 180));
  let dockHeight = $derived(Math.min(height, maxHeight));
  let drag: { y: number; height: number } | null = null;
  let optionsOpen = $state(false);
  let editing = $state<number | null>(null);
  let draft = $state("");
  let renameInput = $state<HTMLInputElement>();
  let closing = $state(false);

  $effect(() => {
    const jobs = sessions.filter((session) => session.busy && !session.ended);
    running = jobs.length > 1 ? jobs.length + " terminals running" :
      jobs[0] ? jobs[0].name + " running" : null;
  });

  function theme() {
    const styles = getComputedStyle(document.documentElement);
    const color = (name: string) => styles.getPropertyValue(name).trim();
    return {
      background: color("--surface"),
      foreground: color("--ink"),
      cursor: color("--ink"),
      selectionBackground: color("--accent-soft"),
    };
  }

  onMount(() => {
    const syncTheme = () => {
      for (const session of sessions) {
        if (session.terminal) session.terminal.options.theme = theme();
      }
    };
    const observer = new MutationObserver(syncTheme);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    const media = matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", syncTheme);
    return () => {
      observer.disconnect();
      media.removeEventListener("change", syncTheme);
    };
  });

  export function hasLiveSessions() {
    return sessions.some((session) => !session.ended);
  }

  export function toggle() {
    if (open) {
      hide();
      return;
    }
    open = true;
    if (sessions.length === 0) addSession();
    else void focusTerminal();
  }

  function hide() {
    open = false;
    optionsOpen = false;
    editing = null;
    onHide();
  }

  async function focusTerminal() {
    await tick();
    if (open && editing === null) {
      document.getElementById("terminal-tab-" + activeKey)?.scrollIntoView({ block: "nearest", inline: "nearest" });
      active?.fit?.fit();
      active?.terminal?.focus();
    }
  }

  function addSession() {
    optionsOpen = false;
    editing = null;
    const key = ++nextKey;
    sessions.push({ key, name: "Terminal " + key, id: null, busy: false, ended: false, disposed: false, message: "" });
    activeKey = key;
  }

  function select(session: Session) {
    activeKey = session.key;
    optionsOpen = false;
    editing = null;
    void focusTerminal();
  }

  function moveTab(event: KeyboardEvent, session: Session) {
    if (!["Home", "End", "ArrowLeft", "ArrowRight"].includes(event.key)) return;
    const index = sessions.indexOf(session);
    const step = event.key === "ArrowLeft" ? -1 : 1;
    const next = event.key === "Home" ? 0 : event.key === "End" ? sessions.length - 1 :
      (index + step + sessions.length) % sessions.length;
    event.preventDefault();
    activeKey = sessions[next].key;
    document.getElementById("terminal-tab-" + activeKey)?.focus();
  }

  function viewport(node: HTMLElement, session: Session) {
    const observer = new ResizeObserver(() => {
      if (node.clientWidth && node.clientHeight) session.fit?.fit();
    });
    observer.observe(node);
    void connect(node, session);
    return {
      destroy() {
        session.disposed = true;
        observer.disconnect();
        session.terminal?.dispose();
      },
    };
  }

  async function connect(node: HTMLElement, session: Session) {
    try {
      const [{ Terminal }, { FitAddon }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
      if (session.disposed) return;
      const terminal = new Terminal({
        fontFamily: "SF Mono, Menlo, monospace",
        fontSize: 13,
        lineHeight: 1.25,
        cursorBlink: true,
        scrollback: 4_000,
        minimumContrastRatio: 4.5,
        theme: theme(),
        disableStdin: true,
      });
      const fit = new FitAddon();
      session.terminal = terminal;
      session.fit = fit;
      terminal.loadAddon(fit);
      terminal.open(node);
      if (node.clientWidth && node.clientHeight) fit.fit();

      let pendingInput = Promise.resolve();
      terminal.onData((data) => {
        const id = session.id;
        if (id === null || session.ended) return;
        pendingInput = pendingInput.then(() => terminalApi.write(id, data)).catch((error) => {
          if (!session.ended && !session.disposed) session.message = String(error);
        });
      });
      terminal.onResize(({ cols, rows }) => {
        if (session.id !== null && !session.ended) {
          void terminalApi.resize(session.id, cols, rows).catch(() => {});
        }
      });

      const initial = { cols: terminal.cols, rows: terminal.rows };
      const id = await terminalApi.open(initial.cols, initial.rows, (event) => {
        if (session.disposed) return;
        if (event.type === "output") {
          terminal.write(Uint8Array.from(event.data), () => {
            void terminalApi.acknowledge(event.id, event.data.length).catch(() => {});
          });
        } else if (event.type === "busy") {
          session.busy = event.busy;
        } else if (event.type === "exit") {
          session.ended = true;
          session.busy = false;
          terminal.options.disableStdin = true;
          session.message ||= event.code === null ? "Shell exited." : "Shell exited with code " + event.code + ".";
        } else {
          session.message = event.message;
        }
      });
      if (session.disposed) {
        await terminalApi.close(id);
        return;
      }
      session.id = id;
      if (session.ended) return;
      terminal.options.disableStdin = false;
      if (initial.cols !== terminal.cols || initial.rows !== terminal.rows) {
        void terminalApi.resize(id, terminal.cols, terminal.rows).catch(() => {});
      }
      if (session.key === activeKey) void focusTerminal();
    } catch (error) {
      if (session.disposed) return;
      session.ended = true;
      session.message = "Could not start the terminal. " + String(error);
    }
  }

  async function rename(session: Session) {
    activeKey = session.key;
    optionsOpen = false;
    draft = session.name;
    editing = session.key;
    await tick();
    renameInput?.select();
    renameInput?.focus();
  }

  function saveName(event: SubmitEvent, session: Session) {
    event.preventDefault();
    session.name = draft.trim() || session.name;
    editing = null;
    void focusTerminal();
  }

  async function endSession() {
    const session = active;
    if (!session || closing) return;
    optionsOpen = false;
    closing = true;
    try {
      if (session.busy && !session.ended && !await ask("End this terminal and stop its running command?", {
        title: "End terminal session?",
        okLabel: "End Session",
        cancelLabel: "Keep Running",
      })) return;
      if (session.id !== null) await terminalApi.close(session.id);
      const index = sessions.indexOf(session);
      sessions.splice(index, 1);
      if (!sessions.length) hide();
      else if (activeKey === session.key) select(sessions[Math.min(index, sessions.length - 1)]);
    } catch (error) {
      session.message = String(error);
    } finally {
      closing = false;
    }
  }

  function resize(nextHeight: number) {
    height = Math.max(150, Math.min(nextHeight, maxHeight));
  }
</script>

<svelte:window bind:innerHeight={windowHeight} />

<section id="terminal-panel" class="dock" aria-label="Terminal" bind:this={panel} hidden={!open} style:height={dockHeight + "px"}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (The resizable separator is a keyboard-operated splitter.) -->
  <div class="grip" role="separator" aria-label="Resize terminal" aria-orientation="horizontal"
    aria-valuemin="150" aria-valuemax={maxHeight} aria-valuenow={dockHeight} tabindex="0"
    onpointerdown={(event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      drag = { y: event.clientY, height: panel.clientHeight };
      event.currentTarget.setPointerCapture(event.pointerId);
    }}
    onpointermove={(event) => { if (drag) resize(drag.height + drag.y - event.clientY); }}
    onlostpointercapture={() => (drag = null)}
    onkeydown={(event) => {
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      resize(panel.clientHeight + (event.key === "ArrowUp" ? 16 : -16));
    }}><span></span></div>
  <header class="toolbar">
    <span class="title"><span aria-hidden="true">&gt;_</span> Terminal</span>
    <div class="tabs" role="tablist" aria-label="Terminal sessions">
      {#each sessions as session (session.key)}
        {#if editing === session.key}
          <form class="rename" onsubmit={(event) => saveName(event, session)}>
            <input bind:this={renameInput} bind:value={draft} maxlength="60" aria-label="Terminal name"
              onkeydown={(event) => { if (event.key === "Escape") { editing = null; void focusTerminal(); } }} />
          </form>
        {:else}
          <button class="tab" role="tab" id={"terminal-tab-" + session.key}
            aria-selected={activeKey === session.key} aria-controls={"terminal-session-" + session.key}
            tabindex={activeKey === session.key ? 0 : -1} title={session.name}
            onclick={() => select(session)} ondblclick={() => void rename(session)}
            onkeydown={(event) => moveTab(event, session)}>
            {#if session.busy && !session.ended}<span class="running-dot" role="img" aria-label="Running"></span>{/if}
            <span>{session.name}</span>
          </button>
        {/if}
      {/each}
    </div>
    <button class="add" aria-label="New terminal" title="New terminal" onclick={addSession}>+</button>
    <span class="folder" title={"New terminals start in " + folder}>{folder}</span>
    {#if active}
      <details class="options" bind:open={optionsOpen}>
        <summary aria-label="Terminal actions" title="Terminal actions">⋯</summary>
        <div class="menu">
          <button onclick={() => active && void rename(active)}>Rename Tab</button>
          <button disabled={closing} onclick={() => void endSession()}>{active.ended ? "Close Tab" : "End Session"}</button>
        </div>
      </details>
    {/if}
    <button class="hide" aria-label="Hide terminal" title="Hide terminal (Control + backtick)" onclick={hide}>Hide</button>
  </header>
  {#each sessions as session (session.key)}
    <div role="tabpanel" class="session" id={"terminal-session-" + session.key}
      aria-label={session.name} hidden={session.key !== activeKey}>
      <div class="viewport" use:viewport={session}></div>
      {#if session.message}<p class="message" role="status">{session.message}</p>{/if}
    </div>
  {/each}
</section>

<style>
  .dock { flex: none; display: flex; flex-direction: column; background: var(--surface); border-top: 1px solid var(--rule); min-width: 0; }
  .dock[hidden], .session[hidden] { display: none; }
  .grip { flex: none; display: grid; place-items: center; height: 9px; cursor: ns-resize; touch-action: none; }
  .grip span { width: 34px; height: 3px; border-radius: 2px; background: var(--ink-faint); }
  .grip:hover span, .grip:focus-visible span { background: var(--accent); }
  .toolbar { flex: none; height: 40px; display: flex; align-items: center; gap: 8px; padding: 0 14px 0 17px; border-bottom: 1px solid var(--rule); }
  .title { display: flex; align-items: center; gap: 7px; font-weight: 650; font-size: 13px; flex: none; }
  .title span { font-family: var(--mono); color: var(--ink-soft); }
  .tabs { display: flex; align-items: center; overflow-x: auto; scrollbar-width: none; min-width: 0; }
  .tab { display: flex; flex: none; align-items: center; gap: 7px; max-width: 185px; height: 36px; padding: 0 10px; border-bottom: 2px solid transparent; color: var(--ink-soft); font-size: 13px; }
  .tab span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tab[aria-selected="true"] { border-bottom-color: var(--accent); color: var(--ink); font-weight: 650; }
  .tab:focus-visible { outline-offset: -2px; }
  .running-dot { width: 7px; height: 7px; background: var(--ok); border-radius: 50%; flex: none; }
  .add, .hide, summary { flex: none; border-radius: 6px; color: var(--ink-soft); }
  .add, summary { width: 26px; height: 26px; display: grid; place-items: center; font-size: 18px; }
  .add:hover, .hide:hover, summary:hover, .menu button:hover { background: var(--bg); color: var(--ink); }
  .hide { border: 1px solid var(--rule); padding: 4px 8px; font-size: 12px; }
  .folder { margin-left: auto; color: var(--ink-soft); font: 11px var(--mono); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .options { flex: none; position: relative; z-index: 1; }
  summary { cursor: pointer; list-style: none; }
  summary::-webkit-details-marker { display: none; }
  .menu { position: absolute; top: 27px; right: 0; width: 132px; padding: 4px; background: var(--surface); border: 1px solid var(--rule); border-radius: 7px; box-shadow: 0 4px 12px #0002; }
  .menu button { display: block; width: 100%; text-align: left; padding: 5px 7px; border-radius: 4px; font-size: 13px; }
  .rename { margin: 0 2px; }
  .rename input { width: 110px; border: 1px solid var(--line); border-radius: 4px; background: var(--bg); padding: 3px 5px; font-size: 13px; }
  .session { flex: 1; min-height: 0; display: flex; flex-direction: column; padding: 13px 16px 8px 19px; }
  .viewport { flex: 1; min-height: 0; min-width: 0; }
  .viewport :global(.xterm) { height: 100%; }
  .viewport :global(.xterm-viewport) { background-color: var(--surface); }
  .message { flex: none; margin: 4px 0 0; color: var(--ink-soft); font-size: 12px; }
</style>
