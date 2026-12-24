<script lang="ts">
  import { onMount } from 'svelte';

  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import {
    type DlcInfo,
    type Download,
    downloadsApi,
    type Game,
    type InstallationView,
    installApi,
    libraryApi,
    type Release,
    securityApi,
    type SecurityReport,
    testsApi,
    toApiError,
  } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Cover from '$lib/components/Cover.svelte';
  import DownloadItem from '$lib/components/DownloadItem.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import ImageZoom from '$lib/components/ImageZoom.svelte';
  import InstallationPanel from '$lib/components/install/InstallationPanel.svelte';
  import InstallDialog from '$lib/components/install/InstallDialog.svelte';
  import InstallProgress from '$lib/components/install/InstallProgress.svelte';
  import UninstallDialog from '$lib/components/install/UninstallDialog.svelte';
  import RemoveGameDialog from '$lib/components/games/RemoveGameDialog.svelte';
  import ManualSearch from '$lib/components/ManualSearch.svelte';
  import RiskBadges from '$lib/components/RiskBadges.svelte';
  import ScreenshotStrip from '$lib/components/ScreenshotStrip.svelte';
  import PasswordDialog from '$lib/components/security/PasswordDialog.svelte';
  import PrerequisitesNotice from '$lib/components/prerequisites/PrerequisitesNotice.svelte';
  import SecurityReportCard from '$lib/components/security/SecurityReportCard.svelte';
  import TestProgress from '$lib/components/security/TestProgress.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import CrossSeedCard from '$lib/components/games/CrossSeedCard.svelte';
  import DlcCard from '$lib/components/games/DlcCard.svelte';
  import InstallBadges from '$lib/components/games/InstallBadges.svelte';
  import UpdatesCard from '$lib/components/games/UpdatesCard.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { installOf, isRunning } from '$lib/stores/installs.svelte';
  import { testsOf } from '$lib/stores/tests.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatDateTime, releaseLabel } from '$lib/utils/format';
  import { installLabel } from '$lib/utils/installs';
  import { isPartialRelease, mayBeDlc, versionLabel } from '$lib/utils/releases';
  import { isCompleteTest } from '$lib/utils/testing';

  const gameId = $derived(Number(page.params.id));

  let game = $state<Game | null>(null);
  let error = $state<string | null>(null);
  let refreshing = $state(false);
  let confirmRemove = $state(false);
  let zoomed = $state<string | null>(null);
  let downloads = $state<Download[]>([]);
  let reports = $state<SecurityReport[]>([]);
  let analysing = $state(false);
  let installation = $state<InstallationView | null>(null);
  let installDownloadId = $state<number | null>(null);
  let launching = $state(false);
  let chooseExecutable = $state(false);
  let uninstalling = $state(false);
  /** The description is cut to 6 lines until the user asks for more. */
  let aboutText = $state<HTMLParagraphElement | null>(null);
  let aboutExpanded = $state(false);
  let aboutClamped = $state(false);

  $effect(() => {
    // Measured again when the description changes; the button shows only when it is cut.
    void game?.description;
    if (aboutText && !aboutExpanded) {
      aboutClamped = aboutText.scrollHeight > aboutText.clientHeight + 1;
    }
  });

  const completedDownloads = $derived(downloads.filter((download) => download.state === 'completed'));
  const isApplied = (download: Download) =>
    installation?.components.some((component) => component.downloadId === download.id) ?? false;
  /** The download the page is about: the last one not installed yet, otherwise the game itself. */
  const completedDownload = $derived(
    completedDownloads.find((download) => !isApplied(download)) ??
      completedDownloads.find((download) => download.id === installation?.downloadId) ??
      completedDownloads[0] ??
      null,
  );
  /** The next step is about this download, not about the installed game. */
  const waiting = $derived(completedDownload !== null && !isApplied(completedDownload));
  const gameTests = $derived(testsOf(gameId));
  const isTesting = (download: Download) => gameTests.some((test) => test.downloadId === download.id);
  const latestTest = $derived(
    reports.find((report) => report.kind === 'sandbox' && report.downloadId === completedDownload?.id) ?? null,
  );
  const tested = $derived(isCompleteTest(latestTest?.verdict));
  let startingTest = $state(false);
  let confirmDeleteDownload = $state(false);
  let deletingDownload = $state(false);

  /** Download whose password is asked. */
  let askingPassword = $state<number | null>(null);

  async function startTest(downloadId: number) {
    startingTest = true;
    try {
      await testsApi.start(downloadId);
      notify('info', t('test.queued'));
    } catch (err) {
      // A protected archive: the password is asked, then the test starts.
      if (toApiError(err).code === 'install_password') {
        askingPassword = downloadId;
      } else {
        notifyError(err);
      }
    } finally {
      startingTest = false;
    }
  }

  async function deleteDownload() {
    if (!completedDownload || !game) return;
    deletingDownload = true;
    try {
      await downloadsApi.remove(completedDownload.id, true, true);
      notify('success', t('test.downloadDeleted'));
      await loadDownloads(game.id);
    } catch (err) {
      notifyError(err);
    } finally {
      deletingDownload = false;
      confirmDeleteDownload = false;
    }
  }

  /** DLC searched in the manual search, instead of the game. */
  let searchedDlc = $state<DlcInfo | null>(null);

  function searchDlc(dlc: DlcInfo) {
    searchedDlc = dlc;
    searchAnotherRelease();
  }

  function searchAnotherRelease() {
    document.getElementById('manual-search')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }
  const installing = $derived(installOf(gameId));
  const running = $derived(isRunning(gameId));

  async function loadInstallation(id: number) {
    try {
      installation = await installApi.get(id);
    } catch {
      installation = null;
    }
  }

  async function play() {
    if (!game) return;
    if (installation && !installation.executable) {
      chooseExecutable = true;
      return;
    }
    launching = true;
    try {
      await installApi.launch(game.id);
    } catch (err) {
      notifyError(err);
    } finally {
      launching = false;
    }
  }

  async function loadReports(id: number) {
    try {
      reports = await securityApi.forGame(id);
    } catch {
      reports = [];
    }
  }

  async function runStaticAnalysis() {
    if (!completedDownload || !game) return;
    analysing = true;
    try {
      await securityApi.runStatic(completedDownload.id);
      await loadReports(game.id);
    } catch (err) {
      notifyError(err);
    } finally {
      analysing = false;
    }
  }
  let riskyRelease = $state<Release | null>(null);
  let sending = $state<number | null>(null);

  async function loadDownloads(id: number) {
    try {
      downloads = await downloadsApi.forGame(id);
    } catch {
      downloads = [];
    }
  }

  /** Text about a release that is not enough to play a game that is not installed. */
  function typeWarning(release: Release): string | null {
    if (installation) return null;
    if (isPartialRelease(release)) return t(`downloads.typeWarning.${release.releaseType}`);
    return mayBeDlc(release) ? t('downloads.typeWarning.unsure') : null;
  }

  function requestDownload(release: Release) {
    if (release.riskFlags.length > 0 || typeWarning(release)) {
      riskyRelease = release;
    } else {
      void sendRelease(release);
    }
  }

  async function sendRelease(release: Release) {
    riskyRelease = null;
    sending = release.id;
    try {
      await downloadsApi.start(release.id);
      notify('success', t('downloads.sent', { title: release.title }));
      if (game) {
        await Promise.all([load(game.id), loadDownloads(game.id)]);
      }
    } catch (err) {
      notifyError(err);
    } finally {
      sending = null;
    }
  }

  onMount(() => {
    const subscriptions = [
      onEvent('downloads-changed', () => {
        if (game) void loadDownloads(game.id);
      }),
      onEvent('library-changed', (gameId) => {
        if (game && gameId === game.id) {
          void load(game.id);
          void loadInstallation(game.id);
        }
      }),
      onEvent('security-changed', (gameId) => {
        if (game && gameId === game.id) void loadReports(game.id);
      }),
      onEvent('install-finished', (finished) => {
        if (game && finished.gameId === game.id) {
          void loadInstallation(game.id);
          if (finished.ok && finished.needsExecutable) chooseExecutable = true;
        }
      }),
    ];
    return () => {
      for (const stop of subscriptions) stop();
    };
  });

  async function load(id: number) {
    error = null;
    try {
      game = await libraryApi.get(id);
    } catch (err) {
      error = errorMessage(err);
    }
  }

  $effect(() => {
    game = null;
    aboutExpanded = false;
    downloads = [];
    reports = [];
    installation = null;
    chooseExecutable = false;
    searchedDlc = null;
    void load(gameId);
    void loadDownloads(gameId);
    void loadReports(gameId);
    void loadInstallation(gameId);
  });

  async function refresh() {
    if (!game) return;
    refreshing = true;
    try {
      game = await libraryApi.refreshMetadata(game.id);
      notify('success', t('game.refreshed'));
    } catch (err) {
      notifyError(err);
    } finally {
      refreshing = false;
    }
  }

  const released = $derived(
    game ? releaseLabel(game.releaseDate, game.releaseDateLabel, getLocale(), t('common.unknown')) : '',
  );
</script>

{#snippet downloadActions(download: Download, highlighted: boolean)}
  <button
    class={['btn', highlighted && !tested ? 'btn-primary' : '']}
    onclick={() => startTest(download.id)}
    disabled={startingTest || isTesting(download)}
  >
    {#if startingTest}<Spinner size={15} />{:else}<Icon name="flask" size={16} />{/if}
    {isTesting(download) ? t('test.inProgress') : t('test.start')}
  </button>
  <button class={['btn', highlighted && tested ? 'btn-primary' : '']} onclick={() => (installDownloadId = download.id)}>
    <Icon name="package" size={16} />
    {t(installLabel(download, installation))}
  </button>
{/snippet}

{#if error}
  <div class="mx-auto max-w-6xl px-8 py-7">
    <EmptyState icon="alert" title={t('errors.generic')} description={error}>
      <a class="btn" href={resolve('/library')}>
        <Icon name="chevronLeft" size={16} />
        {t('nav.library')}
      </a>
    </EmptyState>
  </div>
{:else if !game}
  <div class="flex h-full items-center justify-center"><Spinner size={26} /></div>
{:else}
  <div class="relative h-72 overflow-hidden">
    <Cover
      sources={[game.images.hero, game.images.header, game.images.coverFallback]}
      alt={game.title}
      letterbox={false}
      class="h-full w-full"
    />
    <div class="absolute inset-0 bg-gradient-to-t from-bg via-bg/50 to-bg/10"></div>
    <a
      href={resolve('/library')}
      class="btn btn-sm absolute top-5 left-6 border-white/10 bg-black/40 text-white backdrop-blur hover:bg-black/60"
    >
      <Icon name="chevronLeft" size={15} />
      {t('nav.library')}
    </a>
  </div>

  <div class="mx-auto -mt-36 max-w-6xl px-8 pb-10">
    <div class="relative grid grid-cols-[13rem_1fr] gap-8">
      <Cover
        sources={[game.images.cover, game.images.coverFallback]}
        alt={game.title}
        class="aspect-[2/3] w-52 rounded-2xl border border-line shadow-panel"
      />
      <div class="min-w-0 pt-20">
        <div class="flex flex-wrap items-center gap-3">
          <h1 class="text-3xl font-semibold tracking-tight">{game.title}</h1>
          <StatusBadge status={game.status} releaseState={game.releaseState} removing={game.removal !== null} />
          <InstallBadges install={game.install} />
        </div>
        {#if game.install?.foundByScan}
          <p class="mt-2 text-sm text-muted">{t('games.foundByScanHint')}</p>
        {/if}
        {#if game.status === 'error' && game.statusDetail}
          <p class="mt-2 text-sm text-danger">{game.statusDetail}</p>
        {/if}
        {#if game.removal}
          <div class="mt-3 space-y-2 rounded-lg bg-danger/10 px-3 py-2 text-sm text-danger">
            <p>{t('removal.left', { count: game.removal.fileCount + game.removal.torrents.length })}</p>
            <ul class="max-h-40 space-y-0.5 overflow-y-auto font-mono text-xs">
              {#each game.removal.files as file (file)}
                <li class="truncate" title={file}>{file}</li>
              {/each}
              {#each game.removal.torrents as torrent (torrent)}
                <li class="truncate" title={torrent}>{t('removal.torrentLeft', { name: torrent })}</li>
              {/each}
            </ul>
            {#if game.removal.fileCount > game.removal.files.length}
              <p class="text-xs">{t('uninstall.more', { count: game.removal.fileCount - game.removal.files.length })}</p>
            {/if}
            <button class="btn btn-sm" onclick={() => (confirmRemove = true)}>{t('uninstall.retry')}</button>
          </div>
        {/if}
        <div class="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1 text-sm text-muted">
          <span class="inline-flex items-center gap-1.5"><Icon name="clock" size={14} />{released}</span>
          <span>{t('game.addedOn', { date: formatDateTime(game.addedAt, getLocale()) })}</span>
          {#if game.steamAppid}
            <span class="chip">Steam {game.steamAppid}</span>
          {:else if game.igdbId}
            <span class="chip">IGDB {game.igdbId}</span>
          {/if}
        </div>
        {#if game.genres.length > 0}
          <div class="mt-3 flex flex-wrap gap-1.5">
            {#each game.genres as genre (genre)}
              <span class="chip">{genre}</span>
            {/each}
          </div>
        {/if}

        <div class="mt-6 flex flex-wrap gap-2">
          {#if installation}
            {#if running}
              <span class="btn btn-primary pointer-events-none opacity-80">
                <Icon name="play" size={16} />
                {t('install.running')}
              </span>
            {:else}
              <button class="btn btn-primary" onclick={play} disabled={launching || installing !== null}>
                {#if launching}<Spinner size={15} class="text-accent-fg" />{:else}<Icon name="play" size={16} />{/if}
                {t('install.play')}
              </button>
            {/if}
            <button class="btn" onclick={() => (uninstalling = true)} disabled={running || installing !== null}>
              <Icon name="trash" size={16} />
              {t('uninstall.action')}
            </button>
          {/if}
          {#if completedDownload && !installing}
            {@render downloadActions(completedDownload, waiting && !installation)}
          {/if}
          <button class="btn" onclick={refresh} disabled={refreshing}>
            {#if refreshing}<Spinner size={15} />{:else}<Icon name="refresh" size={16} />{/if}
            {t('game.refreshMetadata')}
          </button>
          <button class="btn btn-ghost text-danger" onclick={() => (confirmRemove = true)}>
            <Icon name="trash" size={16} />
            {t('game.remove')}
          </button>
        </div>
        <PrerequisitesNotice {gameId} testable={completedDownload !== null && !tested} />
      </div>
    </div>

    <div class="mt-10 space-y-8">
      {#if game.description}
        <section>
          <h2 class="label">{t('game.about')}</h2>
          <p
            bind:this={aboutText}
            class={[
              'max-w-3xl text-sm leading-relaxed whitespace-pre-line text-fg/90',
              !aboutExpanded && 'line-clamp-6',
            ]}
          >{game.description}</p>
          {#if aboutClamped || aboutExpanded}
            <button class="btn btn-sm btn-ghost mt-1 -ml-2" onclick={() => (aboutExpanded = !aboutExpanded)}>
              <Icon name="chevronDown" size={14} class={aboutExpanded ? 'rotate-180' : ''} />
              {aboutExpanded ? t('game.showLess') : t('game.showMore')}
            </button>
          {/if}
        </section>
      {/if}

      {#if game.images.screenshots.length > 0}
        <section>
          <h2 class="label">{t('discover.screenshots')}</h2>
          <ScreenshotStrip screenshots={game.images.screenshots} large onzoom={(url) => (zoomed = url)} />
        </section>
      {/if}

      {#if installing || installation}
        <section>
          <h2 class="label">{t('install.section')}</h2>
          {#if installing}
            <InstallProgress status={installing} />
          {:else if installation}
            <InstallationPanel
              {installation}
              {running}
              bind:choosing={chooseExecutable}
              onchanged={() => game && loadInstallation(game.id)}
            />
          {/if}
        </section>
      {/if}

      {#if installation}
        <UpdatesCard
          {gameId}
          installed={versionLabel(installation)}
          downloaded={downloads.map((download) => download.releaseId)}
          busy={sending !== null}
          ondownload={requestDownload}
        />
      {/if}

      <DlcCard {gameId} installed={installation !== null} onsearch={searchDlc} />

      {#if downloads.length > 0}
        <section>
          <h2 class="label">{t('downloads.forGame')}</h2>
          <div class="space-y-3">
            {#each downloads as download (download.id)}
              <DownloadItem {download}>
                {#if completedDownloads.length > 1 && download.state === 'completed' && !installing}
                  {@render downloadActions(download, false)}
                {/if}
              </DownloadItem>
            {/each}
          </div>
        </section>
      {/if}

      <CrossSeedCard {gameId} />

      {#if reports.length > 0 || completedDownload}
        <section>
          <div class="mb-2 flex items-center justify-between">
            <h2 class="label mb-0">{t('security.title')}</h2>
            {#if completedDownload}
              <button class="btn btn-sm" onclick={runStaticAnalysis} disabled={analysing}>
                {#if analysing}<Spinner size={13} />{:else}<Icon name="shield" size={14} />{/if}
                {t('security.runStatic')}
              </button>
            {/if}
          </div>
          <div class="space-y-3">
            {#each gameTests as test (test.reportId)}
              <TestProgress status={test} />
            {/each}
            {#each reports as report (report.id)}
              {#if report.verdict !== 'running' || report.kind === 'static'}
                <SecurityReportCard {report}>
                  {#snippet actions()}
                    {#if report.id === latestTest?.id && tested && completedDownload && waiting}
                      <button class="btn btn-sm btn-primary" onclick={() => (installDownloadId = completedDownload?.id ?? null)}>
                        <Icon name="package" size={14} />
                        {t(installLabel(completedDownload, installation))}
                      </button>
                      <button class="btn btn-sm" onclick={() => (confirmDeleteDownload = true)}>
                        <Icon name="trash" size={14} />
                        {t('test.deleteDownload')}
                      </button>
                      <button class="btn btn-sm" onclick={searchAnotherRelease}>
                        <Icon name="search" size={14} />
                        {t('test.searchAnother')}
                      </button>
                    {/if}
                  {/snippet}
                </SecurityReportCard>
              {/if}
            {/each}
          </div>
        </section>
      {/if}

      {#key game.id}
        <div id="manual-search" class="scroll-mt-6"></div>
        {#if game.releaseState === 'upcoming'}
          <section class="card px-5 py-4">
            <h2 class="text-base font-semibold">{t('search.title')}</h2>
            <p class="mt-2 flex items-center gap-2 text-sm">
              <Icon name="clock" size={15} class="text-info" />
              {t('game.unreleased')}
              {#if game.releaseDateLabel || game.releaseDate}<span class="text-muted">· {released}</span>{/if}
            </p>
            <p class="mt-1 text-xs text-muted">{t('game.unreleasedHint')}</p>
          </section>
        {:else}
        {#if game.releaseState === 'released'}
          <p class="flex items-center gap-2 rounded-lg border border-accent/40 bg-accent/10 px-4 py-2.5 text-sm">
            <Icon name="check" size={15} class="text-accent-strong" />
            {t('game.releasedHint')}
          </p>
        {/if}
        <ManualSearch gameId={game.id} bind:dlc={searchedDlc} onsearched={() => game && load(game.id)}>
          {#snippet actions(release: Release)}
            <button
              class="btn btn-primary btn-sm whitespace-nowrap"
              disabled={!release.hasDownload || sending !== null}
              onclick={() => requestDownload(release)}
            >
              {#if sending === release.id}<Spinner size={13} class="text-accent-fg" />{:else}<Icon
                  name="downloads"
                  size={14}
                />{/if}
              {t('search.download')}
            </button>
          {/snippet}
        </ManualSearch>
        {/if}
      {/key}

    </div>
  </div>

  <ConfirmDialog
    open={riskyRelease !== null}
    title={t('downloads.riskyTitle')}
    message={t('downloads.riskyMessage', { title: riskyRelease?.title ?? '' })}
    confirmLabel={t('downloads.downloadAnyway')}
    danger
    onconfirm={() => riskyRelease && sendRelease(riskyRelease)}
    oncancel={() => (riskyRelease = null)}
  >
    {#if riskyRelease}
      {@const warning = typeWarning(riskyRelease)}
      {#if warning}
        <p class="mb-2 rounded-lg bg-warning/10 px-2.5 py-1.5 text-sm text-warning">{warning}</p>
      {/if}
      <RiskBadges flags={riskyRelease.riskFlags} detailed />
    {/if}
  </ConfirmDialog>

  <ConfirmDialog
    open={confirmDeleteDownload}
    title={t('test.deleteDownloadTitle')}
    message={t('test.deleteDownloadMessage')}
    confirmLabel={t('test.deleteDownload')}
    danger
    busy={deletingDownload}
    onconfirm={deleteDownload}
    oncancel={() => (confirmDeleteDownload = false)}
  />

  <UninstallDialog
    open={uninstalling}
    gameId={game.id}
    title={game.title}
    onclose={() => (uninstalling = false)}
    ondone={() => {
      if (!game) return;
      void load(game.id);
      void loadInstallation(game.id);
    }}
  />

  <InstallDialog
    open={installDownloadId !== null}
    downloadId={installDownloadId}
    onclose={() => (installDownloadId = null)}
  />

  {#if askingPassword !== null}
    <PasswordDialog
      open
      downloadId={askingPassword}
      onclose={() => (askingPassword = null)}
      onunlocked={() => askingPassword !== null && startTest(askingPassword)}
    />
  {/if}

  <RemoveGameDialog
    open={confirmRemove}
    gameId={game.id}
    title={game.title}
    onclose={() => (confirmRemove = false)}
    onremoved={() => void goto(resolve('/library'))}
    onincomplete={() => {
      if (!game) return;
      void load(game.id);
      void loadDownloads(game.id);
      void loadInstallation(game.id);
    }}
  />
{/if}

<ImageZoom src={zoomed} onclose={() => (zoomed = null)} />
