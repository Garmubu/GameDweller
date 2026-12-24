import type { DiagnosticCause, DiagnosticEvent, DiagnosticSynthesis, StackFrame } from '$lib/api';

import type { Translate, TranslateOr } from './activity';

/** Windows exit and exception codes with a known meaning (`test.diagnostic.codes.<hex>`). */
const KNOWN_CODES = new Set([
  'c0000005',
  'c0000409',
  'c0000135',
  'c000007b',
  'e06d7363',
  '80000003',
  'c00000fd',
  'c0000142',
  'c0000139',
  'c000001d',
  'c0000094',
  'c0000374',
]);

/** Categories of module that point to a probable cause (`test.diagnostic.causes.<id>`). */
const CAUSES = new Set(['graphics', 'platform', 'audio', 'input', 'files', 'wait', 'sandbox_ipc']);

/** `0:12`, `1:05`: time since the start of the game. */
export function formatClock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

/** `0xC0000005`. */
export function formatCode(code: number): string {
  return `0x${(code >>> 0).toString(16).toUpperCase().padStart(8, '0')}`;
}

/** `0xC0000135 (DLL not found)`, the code alone when its meaning is unknown, `1` for a small code. */
export function describeCode(code: number, t: Translate): string {
  if (code >>> 0 < 0x10000) return String(code >>> 0);
  const hex = (code >>> 0).toString(16).padStart(8, '0');
  return KNOWN_CODES.has(hex)
    ? t('test.diagnostic.codeWithMeaning', { code: formatCode(code), meaning: t(`test.diagnostic.codes.${hex}`) })
    : formatCode(code);
}

/** `ws2_32!connect`, or the module alone. */
export function formatFrame(frame: StackFrame): string {
  return frame.function ? `${frame.module}!${frame.function}` : frame.module;
}

/** `Error: No disc` on one line, from a message box. */
function shownMessage(message: { title: string; text: string }): string {
  return [message.title, message.text.replace(/\s+/g, ' ')].filter(Boolean).join(': ');
}

/** The sentence that says why the game never opened. */
export function causeSentence(cause: DiagnosticCause, t: Translate): string {
  switch (cause.kind) {
    case 'prerequisite':
      return t(`test.cause.${cause.reason}`, {
        name: t(`prerequisites.names.${cause.prerequisite}`),
        installed: cause.installed ?? '',
        required: cause.required ?? '',
      });
    case 'library':
      return cause.name ? t('test.cause.library', { name: cause.name }) : t('test.cause.unknownLibrary');
    case 'anti_cheat':
      return t('test.cause.antiCheat', { name: cause.name });
    case 'message':
      return t('test.cause.message', { message: shownMessage(cause) });
  }
}

/** The sentence that explains how the game ended, built from the synthesis. */
export function synthesisSentence(synthesis: DiagnosticSynthesis, t: Translate, tOr: TranslateOr): string {
  const at = formatClock(synthesis.atMs ?? 0);
  const parts: string[] = [];
  switch (synthesis.outcome) {
    case 'crashed':
      if (synthesis.code !== undefined) {
        const key = synthesis.startup ? 'crashedAtStartup' : 'crashed';
        parts.push(t(`test.diagnostic.sentence.${key}`, { at, code: describeCode(synthesis.code, t) }));
      } else {
        parts.push(t('test.diagnostic.sentence.crashReport', { at }));
      }
      break;
    case 'hung':
      parts.push(t('test.diagnostic.sentence.hung', { at }));
      break;
    case 'stalled': {
      const values = {
        duration: Math.round((synthesis.durationMs ?? 0) / 1000),
        at,
        until: formatClock((synthesis.atMs ?? 0) + (synthesis.durationMs ?? 0)),
      };
      parts.push(t(`test.diagnostic.sentence.${synthesis.startup ? 'stalledAtStartup' : 'stalled'}`, values));
      parts.push(t(`test.diagnostic.sentence.${synthesis.stoppedAfter ? 'stoppedAfterStall' : 'resumedAfterStall'}`));
      break;
    }
    case 'no_window':
      parts.push(t('test.diagnostic.sentence.noWindow', { at }));
      break;
    case 'closed_by_user':
      parts.push(t('test.diagnostic.sentence.closed', { at }));
      break;
    case 'ran_normally':
      return t('test.diagnostic.sentence.ranNormally');
  }
  const gap = Math.round((synthesis.networkGapMs ?? 0) / 1000);
  if (synthesis.network === 'probable') {
    parts.push(t('test.diagnostic.sentence.networkBefore', { gap }));
  } else if (synthesis.network === 'coincidence') {
    parts.push(t('test.diagnostic.sentence.networkCoincidence', { gap }));
  }
  const thread = synthesis.thread;
  if (thread) {
    const where = formatFrame(thread);
    const key = synthesis.outcome === 'crashed' ? 'threadCrashed' : 'threadWaits';
    parts.push(
      thread.category
        ? t(`test.diagnostic.sentence.${key}Category`, {
            where,
            category: tOr(`test.diagnostic.categories.${thread.category}`, thread.category),
          })
        : t(`test.diagnostic.sentence.${key}`, { where }),
    );
  }
  const service = synthesis.service;
  if (service) {
    parts.push(
      service.id
        ? t('test.diagnostic.sentence.service', {
            service: tOr(`test.diagnostic.services.${service.id}`, service.id),
            name: service.name,
          })
        : t('test.diagnostic.sentence.serviceRefused', { name: service.name }),
    );
  }
  if (synthesis.network === 'probable') {
    parts.push(t('test.diagnostic.sentence.networkCause'));
  } else if (service && thread?.category === 'sandbox_ipc') {
    parts.push(t('test.diagnostic.sentence.notSuspicious'));
  } else if (thread?.category && CAUSES.has(thread.category)) {
    parts.push(t(`test.diagnostic.causes.${thread.category}`));
  }
  if (synthesis.logLine) {
    parts.push(
      synthesis.engine
        ? t('test.diagnostic.sentence.logLineEngine', { engine: engineName(synthesis.engine), line: synthesis.logLine })
        : t('test.diagnostic.sentence.logLine', { line: synthesis.logLine }),
    );
  }
  const explained =
    synthesis.code !== undefined ||
    thread !== undefined ||
    service !== undefined ||
    synthesis.network !== 'none' ||
    synthesis.cause !== undefined ||
    !!synthesis.logLine;
  if (!explained && synthesis.outcome !== 'closed_by_user') {
    parts.push(t('test.diagnostic.sentence.noCause'));
  }
  return parts.join(' ');
}

/** Names of the engines recognised by the test. */
const ENGINES: Record<string, string> = {
  unity: 'Unity',
  unreal: 'Unreal Engine',
  godot: 'Godot',
  gamemaker: 'GameMaker',
  rpgmaker_mv: 'RPG Maker MV/MZ',
  rpgmaker_rgss: 'RPG Maker XP/VX/Ace',
  nwjs: 'NW.js',
  electron: 'Electron',
  renpy: "Ren'Py",
  java: 'Java',
  dosbox: 'DOSBox',
  scummvm: 'ScummVM',
};

/** Name of an engine, or its identifier when it is not known here. */
export function engineName(id: string): string {
  return ENGINES[id] ?? id;
}

/** One line of the timeline. */
export function eventLabel(event: DiagnosticEvent, t: Translate): string {
  const program = event.program ?? '';
  switch (event.kind) {
    case 'exit':
      return t('test.diagnostic.events.exit', {
        program,
        code: event.code !== undefined ? describeCode(event.code, t) : '—',
      });
    case 'network_blocked':
      return event.target
        ? t('test.diagnostic.events.networkTarget', { target: event.target })
        : t('test.diagnostic.events.network_blocked');
    case 'hang_start':
    case 'no_window':
    case 'capture':
      return t(`test.diagnostic.events.${event.kind}`, { program });
    case 'crash_report':
      return t('test.diagnostic.events.crash_report', { program });
    case 'message':
      return t('test.diagnostic.events.message', { program, message: event.message ? shownMessage(event.message) : '' });
    case 'hang_end':
      return t('test.diagnostic.events.hang_end');
  }
}
