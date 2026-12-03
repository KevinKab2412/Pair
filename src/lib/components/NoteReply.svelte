<script lang="ts">
  import { splitCodeReferences, type CodeReference } from "$lib/code-references";
  import { highlightCode } from "$lib/highlight-code";
  import { replyBlocks } from "$lib/reply-blocks";

  let { text, onOpenReference }: { text: string; onOpenReference?: (reference: CodeReference) => void } = $props();
  const blocks = $derived(replyBlocks(text));
</script>

{#each blocks as block}
  {#if block.kind === "code"}
    <div class="code-box">
      {#if block.language}<div class="language">{block.language === "svelte" ? "Svelte" : block.language}</div>{/if}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (Overflowing code needs keyboard scrolling.) -->
      <pre class="hljs" role="region" aria-label={block.language ? `${block.language} code` : "Code block"} tabindex="0"><code>{@html highlightCode(block.text, block.language)}</code></pre>
    </div>
  {:else if onOpenReference}
    <p>{#each splitCodeReferences(block.text) as { text, reference }}{#if reference}<button
      type="button"
      class="code-reference"
      title={`Open ${text} beside the note`}
      onclick={(event) => { event.stopPropagation(); onOpenReference?.(reference); }}
    >{text}</button>{:else}{text}{/if}{/each}</p>
  {:else}
    <p>{block.text}</p>
  {/if}
{/each}

<style>
  p { margin: 0 0 6px; white-space: pre-wrap; overflow-wrap: anywhere; }
  .code-reference { max-width: 100%; padding: 0; font: .82em var(--mono); color: var(--ink); text-align: left; text-decoration: underline; text-decoration-color: var(--ink-faint); text-underline-offset: .18em; overflow-wrap: anywhere; }
  .code-reference:hover { text-decoration-color: currentColor; background: var(--mark); }
  .code-box { margin: 0 0 10px; border: 1px solid var(--rule); border-radius: 8px; overflow: hidden; }
  .language { padding: 5px 12px; color: var(--ink-soft); background: var(--sidebar); font: 500 11px/1.4 var(--mono); overflow-wrap: anywhere; }
  .code-box pre { max-height: 470px; margin: 0; padding: 8px 12px 10px; border-radius: 0; overflow: auto; color: var(--ink); background: var(--code-surface); font: calc(var(--text-size) * .76)/1.65 var(--mono); white-space: pre; tab-size: 2; }
  .code-box code { font: inherit; padding: 0; background: none; }
  .code-box pre:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  @media print {
    .code-box pre { max-height: none; white-space: pre-wrap; }
  }
</style>
