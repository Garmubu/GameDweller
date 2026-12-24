<script lang="ts">
  import type { Diagnostic } from '$lib/api';
  import CopyButton from '$lib/components/CopyButton.svelte';
  import { t, tOr } from '$lib/i18n/index.svelte';
  import { engineName, eventLabel, formatClock, formatFrame, synthesisSentence } from '$lib/utils/diagnostic';

  interface Props {
    diagnostic: Diagnostic;
    /** The synthesis is already shown as the reason of an incomplete test. */
    synthesisShown?: boolean;
  }

  let { diagnostic, synthesisShown = false }: Props = $props();

  /** Events shown in the short timeline. */
  const MAX_EVENTS = 15;

  const sentence = $derived(synthesisSentence(diagnostic.synthesis, t, tOr));
  const events = $derived(diagnostic.events.slice(0, MAX_EVENTS));
  /** Threads of the captures: the main one and those of a known category. */
  const threads = $derived(
    diagnostic.captures.flatMap((capture) =>
      (capture.content?.threads ?? [])
        .filter((thread) => thread.main || thread.category)
        .map((thread) => ({ capture, thread })),
    ),
  );
  const failedCaptures = $derived(diagnostic.captures.filter((capture) => capture.error));
</script>

<section class="space-y-3 rounded-lg border border-warning/40 bg-warning/5 px-4 py-3">
  <h4 class="label">{t('test.diagnostic.title')}</h4>
  {#if !synthesisShown}
    <p>{sentence}</p>
  {/if}

  {#if events.length > 0}
    <div>
      <h5 class="text-xs font-semibold text-muted">{t('test.diagnostic.timeline')}</h5>
      <ol class="mt-1 space-y-0.5 text-xs">
        {#each events as event, index (index)}
          <li class="flex gap-3">
            <span class="w-10 shrink-0 text-right font-mono text-subtle tabular-nums">{formatClock(event.atMs)}</span>
            <span class="break-all">{eventLabel(event, t)}</span>
          </li>
        {/each}
      </ol>
      {#if diagnostic.events.length > events.length}
        <p class="mt-1 text-xs text-subtle">
          {t('test.diagnostic.moreEvents', { count: diagnostic.events.length - events.length })}
        </p>
      {/if}
    </div>
  {/if}

  {#if threads.length > 0}
    <div>
      <h5 class="text-xs font-semibold text-muted">{t('test.diagnostic.threads')}</h5>
      <ul class="mt-1 space-y-1.5 text-xs">
        {#each threads as { capture, thread } (`${capture.atMs}-${thread.id}`)}
          <li>
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="font-mono">{capture.program}</span>
              <span class="text-subtle">
                {thread.main ? t('test.diagnostic.mainThread') : t('test.diagnostic.thread', { id: thread.id })}
              </span>
              {#if thread.category}
                <span class="chip">{tOr(`test.diagnostic.categories.${thread.category}`, thread.category)}</span>
              {/if}
            </div>
            <p class="mt-0.5 font-mono break-all text-muted">
              {thread.frames.map(formatFrame).join(' ← ') || '—'}
            </p>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
  {#each failedCaptures as capture, index (index)}
    <p class="text-xs text-muted">{t('test.diagnostic.captureFailed', { program: capture.program, error: capture.error ?? '' })}</p>
  {/each}

  {#each diagnostic.logs as log (log.path)}
    <details>
      <summary class="cursor-pointer text-xs">
        <span class="font-semibold">{log.main ? t('test.diagnostic.mainLog', { engine: engineName(log.engine ?? '') }) : t('test.diagnostic.log')}</span>
        <span class="ml-1 font-mono break-all text-muted">{log.path}</span>
      </summary>
      <div class="mt-2 space-y-2">
        {#if log.important.length > 0}
          <ul class="space-y-0.5 font-mono text-xs">
            {#each log.important as line (line.number)}
              <li class="break-all"><span class="text-subtle">{line.number}</span> {line.text}</li>
            {/each}
          </ul>
        {/if}
        <div class="flex items-center justify-between gap-2">
          {#if log.skippedLines > 0}
            <span class="text-xs text-subtle">{t('test.diagnostic.skippedLines', { count: log.skippedLines })}</span>
          {:else}
            <span></span>
          {/if}
          <CopyButton text={log.text} />
        </div>
        <pre class="max-h-64 overflow-auto rounded bg-elevated px-3 py-2 font-mono text-xs whitespace-pre-wrap">{log.text}</pre>
      </div>
    </details>
  {/each}
</section>
