import { toApiError } from '$lib/api';
import { tOr } from '$lib/i18n/index.svelte';

/** Translated message of an error returned by a command (falls back to its own text). */
export function errorMessage(error: unknown): string {
  const apiError = toApiError(error);
  return tOr(`errors.${apiError.code}`, apiError.message);
}
