import type { DiagnosticSynthesis, IncompleteReason, Verdict } from '$lib/api';

import type { Translate, TranslateOr } from './activity';
import { causeSentence, synthesisSentence } from './diagnostic';

/** Whether a sandbox test ran the game: only then does the game count as tested. */
export function isCompleteTest(verdict: Verdict | null | undefined): boolean {
  return verdict !== null && verdict !== undefined && !['running', 'error', 'incomplete'].includes(verdict);
}

/** What is known about a test during which the game did not run, crashed or hung. */
interface IncompleteInfo {
  reason: IncompleteReason;
  /** Error code of the installation (`install_archive`…). */
  code?: string | null;
  message?: string | null;
  /** File concerned by the installation error. */
  path?: string | null;
  detail?: string | null;
  runError?: string | null;
  /** Diagnostic of a game that crashed or hung. */
  synthesis?: DiagnosticSynthesis | null;
}

/** `RAR`, `ZIP`, `7z`… from the name of an archive. */
export function archiveFormat(path: string): string {
  const name = path.split(/[\\/]/).pop()?.toLowerCase() ?? '';
  if (/\.(rar|r\d\d)$|\.part\d+\.rar$/.test(name)) return 'RAR';
  if (/\.zip(\.\d+)?$/.test(name)) return 'ZIP';
  if (/\.7z(\.\d+)?$/.test(name)) return '7z';
  const extension = name.includes('.') ? name.split('.').pop() : '';
  return extension ? extension.toUpperCase() : '';
}

/** Sentence explaining why the game did not run, or how it crashed or hung. */
export function incompleteSentence(info: IncompleteInfo, t: Translate, tOr: TranslateOr): string {
  switch (info.reason) {
    case 'install_interrupted':
    case 'no_executable':
    case 'not_run':
    case 'file_too_large':
    case 'game_changed':
    case 'filter_unavailable':
    case 'filter_lost':
    case 'network_blocked':
      return t(`test.incomplete.${info.reason}`);
    case 'run_failed':
      return t('test.incomplete.run_failed', { message: info.runError ?? '' });
    case 'game_crashed':
    case 'game_hung':
      return info.synthesis ? synthesisSentence(info.synthesis, t, tOr) : t(`test.incomplete.${info.reason}`);
    case 'not_started':
      return info.synthesis?.cause ? causeSentence(info.synthesis.cause, t) : t('test.incomplete.not_run');
    case 'install_failed': {
      const message = info.detail ?? info.message ?? '';
      if (info.code === 'install_archive' && info.path) {
        return t('test.incomplete.archive', { format: archiveFormat(info.path), message });
      }
      const error = info.code ? tOr(`errors.${info.code}`, info.message ?? '') : (info.message ?? '');
      return t('test.incomplete.install_failed', { error });
    }
  }
}
