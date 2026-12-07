import { errorMessage } from '$lib/utils/errors';

export type ToastKind = 'info' | 'success' | 'warning' | 'error';

export interface ToastAction {
  label: string;
  run: () => void;
}

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
  action?: ToastAction;
}

let nextId = 1;

export const toasts = $state<{ items: Toast[] }>({ items: [] });

export function dismissToast(id: number): void {
  toasts.items = toasts.items.filter((toast) => toast.id !== id);
}

/** Shows a notification. Errors stay longer on screen. */
export function notify(
  kind: ToastKind,
  message: string,
  options: { action?: ToastAction; durationMs?: number } = {},
): number {
  const id = nextId++;
  toasts.items = [...toasts.items, { id, kind, message, action: options.action }];
  const duration = options.durationMs ?? (kind === 'error' ? 8000 : 4000);
  if (duration > 0) {
    setTimeout(() => dismissToast(id), duration);
  }
  return id;
}

/** Shows the translated message of an error (thrown by a command or anything else). */
export function notifyError(error: unknown, options: { durationMs?: number } = {}): number {
  return notify('error', errorMessage(error), options);
}
