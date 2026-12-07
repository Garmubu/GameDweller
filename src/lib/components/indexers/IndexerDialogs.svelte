<script lang="ts">
  import type { Indexer } from '$lib/api';

  import type { CatalogChoice } from './CatalogBrowser.svelte';
  import CatalogModal from './CatalogModal.svelte';
  import IndexerFormModal from './IndexerFormModal.svelte';
  import SiteFormModal from './SiteFormModal.svelte';

  interface Props {
    /** Definitions offered first in the catalog. */
    suggested?: readonly string[];
    /** Definitions already configured: marked as added in the catalog. */
    added?: string[];
    /** An indexer was added or modified (the form is closed). */
    onsaved: (indexer: Indexer) => void;
  }

  let { suggested = [], added = [], onsaved }: Props = $props();

  let catalogOpen = $state(false);
  let torznabOpen = $state(false);
  let siteOpen = $state(false);
  let editing = $state<Indexer | null>(null);
  let siteDefinition = $state<string | null>(null);

  /** Opens the catalog to add an indexer. */
  export function openCatalog() {
    catalogOpen = true;
  }

  /** Opens the form of a new indexer: a site of the catalog or a Torznab feed. */
  export function configure(choice: CatalogChoice) {
    catalogOpen = false;
    editing = null;
    if (choice.kind === 'torznab') {
      torznabOpen = true;
    } else {
      siteDefinition = choice.id;
      siteOpen = true;
    }
  }

  /** Opens the form of an existing indexer. */
  export function edit(indexer: Indexer) {
    editing = indexer;
    if (indexer.kind === 'cardigann') {
      siteDefinition = indexer.definitionId;
      siteOpen = true;
    } else {
      torznabOpen = true;
    }
  }

  function saved(indexer: Indexer) {
    torznabOpen = false;
    siteOpen = false;
    onsaved(indexer);
  }
</script>

<CatalogModal open={catalogOpen} onclose={() => (catalogOpen = false)} onpick={configure} {suggested} {added} />

<IndexerFormModal open={torznabOpen} indexer={editing} onclose={() => (torznabOpen = false)} onsaved={saved} />

<SiteFormModal
  open={siteOpen}
  definitionId={siteDefinition}
  indexer={editing}
  onclose={() => (siteOpen = false)}
  onsaved={saved}
/>
