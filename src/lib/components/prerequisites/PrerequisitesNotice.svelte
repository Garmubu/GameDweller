<script lang="ts">
  import { onMount } from 'svelte';

  import { type GameRequirements, type LackingPrerequisite, prerequisitesApi } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Icon from '$lib/components/Icon.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import PrerequisiteButton from './PrerequisiteButton.svelte';

  interface Props {
    gameId: number;
    /** The game may still be tested in the sandbox: warn about its anti-cheat program. */
    testable: boolean;
  }

  let { gameId, testable }: Props = $props();

  let requirements = $state<GameRequirements | null>(null);

  async function load(id: number) {
    try {
      const found = await prerequisitesApi.forGame(id);
      if (id === gameId) requirements = found;
    } catch {
      requirements = null;
    }
  }

  function sentence(lacking: LackingPrerequisite): string {
    const key = lacking.reason === 'outdated' ? 'outdated' : requirements?.known ? 'missing' : 'usual';
    return t(`prerequisites.${key}`, {
      name: t(`prerequisites.names.${lacking.prerequisite}`),
      installed: lacking.installed ?? '',
      required: lacking.required ?? '',
    });
  }

  $effect(() => {
    requirements = null;
    void load(gameId);
  });

  onMount(() => {
    const reload = (id: number | null) => {
      if (id === gameId) void load(gameId);
    };
    const subscriptions = [
      onEvent('library-changed', reload),
      onEvent('security-changed', reload),
      onEvent('prerequisites-changed', (progress) => {
        if (progress === null) void load(gameId);
      }),
    ];
    return () => {
      for (const stop of subscriptions) stop();
    };
  });
</script>

{#each requirements?.lacking ?? [] as lacking (lacking.prerequisite)}
  <div class="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
    <p class="flex min-w-0 flex-1 items-start gap-2">
      <Icon name="alert" size={15} class="mt-0.5 shrink-0" />
      {sentence(lacking)}
    </p>
    <PrerequisiteButton prerequisite={lacking.prerequisite} />
  </div>
{/each}
{#if testable && requirements?.antiCheat}
  <p class="mt-4 flex items-start gap-2 rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
    <Icon name="alert" size={15} class="mt-0.5 shrink-0" />
    {t('prerequisites.antiCheat', { name: requirements.antiCheat })}
  </p>
{/if}
