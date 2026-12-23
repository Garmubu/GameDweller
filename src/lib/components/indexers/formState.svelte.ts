import type { Indexer, IndexerTestResult } from '$lib/api';
import { failedTest } from '$lib/utils/catalog';
import { errorMessage } from '$lib/utils/errors';

/** Testing and saving of an indexer form, whatever its fields. */
export class IndexerFormState {
  testing = $state(false);
  saving = $state(false);
  result = $state<IndexerTestResult | null>(null);
  error = $state<string | null>(null);

  /** Forgets what the previous indexer showed. */
  reset() {
    this.result = null;
    this.error = null;
  }

  async test(run: () => Promise<IndexerTestResult>) {
    this.testing = true;
    this.result = null;
    try {
      this.result = await run();
    } catch (err) {
      this.result = failedTest(err);
    } finally {
      this.testing = false;
    }
  }

  async save(run: () => Promise<Indexer>, onsaved: (indexer: Indexer) => void) {
    this.saving = true;
    this.error = null;
    try {
      onsaved(await run());
    } catch (err) {
      this.error = errorMessage(err);
    } finally {
      this.saving = false;
    }
  }
}
