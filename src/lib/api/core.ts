import { invoke } from '@tauri-apps/api/core';

/** Error returned by a backend command. */
export class ApiError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
  }
}

function isCommandError(value: unknown): value is { code: string; message: string } {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as { code?: unknown }).code === 'string' &&
    typeof (value as { message?: unknown }).message === 'string'
  );
}

/** Converts anything thrown by `invoke` into an {@link ApiError}. */
export function toApiError(error: unknown): ApiError {
  if (error instanceof ApiError) {
    return error;
  }
  if (isCommandError(error)) {
    return new ApiError(error.code, error.message);
  }
  if (error instanceof Error) {
    return new ApiError('internal', error.message);
  }
  return new ApiError('internal', String(error));
}

/** Calls a backend command; errors are always {@link ApiError}. */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw toApiError(error);
  }
}
