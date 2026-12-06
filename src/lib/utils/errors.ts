import { toApiError } from '$lib/api';
import { tError } from '$lib/i18n/index.svelte';

/** Translated message of an error code, with its variable part; falls back to `message`. */
export function translateError(code: string | null | undefined, message: string, detail?: string | null): string {
  if (!code) return message;
  return tError(`errors.${code}`, message, detail);
}

/** Translated message of an error returned by a command (falls back to its own text). */
export function errorMessage(error: unknown): string {
  const apiError = toApiError(error);
  return translateError(apiError.code, apiError.message, apiError.detail);
}
