import type { ActivityEvent, ActivityKind, DiagnosticSynthesis, IncompleteReason } from '$lib/api';

import { formatBytes, type Locale } from './format';
import { incompleteSentence } from './testing';

export type Translate = (key: string, params?: Record<string, string | number>) => string;
export type TranslateOr = (key: string, fallback: string, params?: Record<string, string | number>) => string;

/** Groups of event kinds offered as filters in the Activity tab. */
export const ACTIVITY_GROUPS: { id: string; kinds: ActivityKind[] }[] = [
  { id: 'library', kinds: ['game_added', 'game_removed', 'game_released', 'update_found', 'library_scan'] },
  { id: 'search', kinds: ['search'] },
  { id: 'downloads', kinds: ['release_sent', 'download_completed', 'download_failed', 'cross_seed'] },
  { id: 'analyses', kinds: ['static_analysis'] },
  { id: 'tests', kinds: ['sandbox_test'] },
  { id: 'installations', kinds: ['installation', 'uninstallation', 'game_launched'] },
  { id: 'configuration', kinds: ['indexer_changed', 'settings_changed', 'app_started'] },
  { id: 'errors', kinds: ['error'] },
];

function text(data: Record<string, unknown> | null, key: string): string | null {
  const value = data?.[key];
  if (typeof value === 'string' && value !== '') return value;
  if (typeof value === 'number') return String(value);
  return null;
}

/** Translated sentence of an activity event, built from its kind and data. */
export function describeActivity(
  event: ActivityEvent,
  t: Translate,
  tOr: TranslateOr,
  locale: Locale = 'en',
): string {
  const data = event.data;
  const title = text(data, 'title') ?? event.gameTitle ?? '';
  const release = text(data, 'release') ?? title;
  const error = text(data, 'error');
  const code = text(data, 'code');
  const verdict = text(data, 'verdict');
  const action = text(data, 'action');
  switch (event.kind) {
    case 'game_removed':
      if (data?.deleted === true) {
        return t('activity.message.game_removed_deleted', {
          title,
          size: formatBytes(Number(text(data, 'freed') ?? 0), locale),
        });
      }
      return title ? t('activity.message.game_removed', { title }) : event.message;
    case 'game_added':
    case 'game_launched':
    case 'game_released':
      return title ? t(`activity.message.${event.kind}`, { title }) : event.message;
    case 'update_found':
      return t('activity.message.update_found', { title, version: text(data, 'version') ?? '' });
    case 'library_scan': {
      const added = text(data, 'added');
      return added !== null
        ? t('activity.message.library_scan', {
            added: Number(added),
            linked: Number(text(data, 'linked') ?? 0),
            missing: Number(text(data, 'missing') ?? 0),
            unknown: Number(text(data, 'unknown') ?? 0),
          })
        : event.message;
    }
    case 'search': {
      const count = text(data, 'count');
      return count !== null
        ? t('activity.message.search', { title, count: Number(count), indexers: Number(text(data, 'indexers') ?? 0) })
        : event.message;
    }
    case 'release_sent':
      if (text(data, 'protection')) {
        return t('activity.message.release_protected', {
          release,
          protection: t(`protection.${text(data, 'protection')}`),
        });
      }
      if (Array.isArray(data?.excluded)) {
        return t('activity.message.files_excluded', { release, count: data.excluded.length });
      }
      return t('activity.message.release_sent', { release });
    case 'download_completed':
      return t('activity.message.download_completed', { release });
    case 'download_failed':
      return t('activity.message.download_failed', { title, error: error ?? event.message });
    case 'static_analysis':
      return verdict
        ? t('activity.message.static_analysis', { release, verdict: t(`verdict.static.${verdict}`) })
        : event.message;
    case 'sandbox_test':
      if (verdict === 'incomplete' && text(data, 'incomplete')) {
        const reason = incompleteSentence(
          {
            reason: text(data, 'incomplete') as IncompleteReason,
            code,
            message: error,
            path: text(data, 'path'),
            detail: text(data, 'detail'),
            runError: text(data, 'runError'),
            synthesis: (data?.synthesis as DiagnosticSynthesis | null | undefined) ?? null,
          },
          t,
          tOr,
        );
        return t('activity.message.sandbox_test_incomplete', { release, reason });
      }
      if (verdict) {
        const key = data?.shortened === true ? 'sandbox_test_shortened' : 'sandbox_test';
        return t(`activity.message.${key}`, { release, verdict: t(`verdict.sandbox.${verdict}`) });
      }
      if (error) return t('activity.message.sandbox_test_failed', { error });
      return t('activity.message.sandbox_test_queued', { release });
    case 'uninstallation': {
      const failure = text(data, 'uninstallerError');
      if (failure) return t('activity.message.uninstaller_failed', { title, error: failure });
      return t('activity.message.uninstallation', { title, size: formatBytes(Number(text(data, 'freed') ?? 0), locale) });
    }
    case 'installation':
      if (data?.cancelled === true) return t('activity.message.installation_cancelled', { title });
      if (error) {
        const reason = code ? tOr(`errors.${code}`, error) : error;
        return t('activity.message.installation_failed', { title, error: reason });
      }
      if (action === 'rolled_back' || action === 'interrupted') {
        return t(`activity.message.installation_${action}`, { title, version: text(data, 'version') ?? '' });
      }
      if (action === 'updated' || action === 'dlc' || action === 'replaced') {
        return [
          t(`activity.message.installation_${action}`, { title, release }),
          ...(['carriedOver', 'notApplied'] as const).flatMap((key) => {
            const files = data?.[key];
            return Array.isArray(files) && files.length > 0
              ? [t(`activity.message.installation_${key}`, { count: files.length, files: files.slice(0, 5).join(', ') })]
              : [];
          }),
        ].join(' ');
      }
      if (Array.isArray(data?.dropped) && data.dropped.length > 0) {
        const files = data.dropped.map((path) => String(path).split(/[\\/]/).pop()).join(', ');
        return t('activity.message.installation_dropped', { title, files });
      }
      return t('activity.message.installation', { title });
    case 'app_started':
      return t('activity.message.app_started', { version: text(data, 'version') ?? '' });
    case 'cross_seed':
      return t(`activity.message.cross_seed_${action ?? 'added'}`, {
        title,
        indexer: text(data, 'indexer') ?? '',
      });
    case 'settings_changed':
      if (data && 'sandboxie' in data) return t('activity.message.sandboxie_installed');
      return text(data, 'prerequisite')
        ? t('activity.message.prerequisite_installed', { name: t(`prerequisites.names.${text(data, 'prerequisite')}`) })
        : t('activity.message.settings_changed');
    case 'indexer_changed': {
      if (action === 'prowlarr_sync') {
        return t('activity.message.prowlarr_sync', {
          added: Number(text(data, 'added') ?? 0),
          updated: Number(text(data, 'updated') ?? 0),
          removed: Number(text(data, 'removed') ?? 0),
        });
      }
      const name = text(data, 'name');
      if (name && (action === 'added' || action === 'updated' || action === 'deleted')) {
        return t(`activity.message.indexer_${action}`, { name });
      }
      return event.message;
    }
    case 'error':
      return code ? tOr(`errors.${code}`, event.message, { detail: text(data, 'detail') ?? '' }) : event.message;
    default:
      return event.message;
  }
}

/** Identifier of the security report attached to an event, if any. */
export function reportOf(event: ActivityEvent): number | null {
  const value = event.data?.reportId;
  return typeof value === 'number' ? value : null;
}
