import { describe, expect, it } from 'vitest';

import type { DiagnosticSynthesis } from '$lib/api';

import { causeSentence, describeCode, eventLabel, formatClock, formatCode, synthesisSentence } from './diagnostic';
import { incompleteSentence } from './testing';

const t = (key: string, params?: Record<string, string | number>) =>
  params ? `${key} ${JSON.stringify(params)}` : key;
const tOr = (key: string, fallback: string) => (key.startsWith('test.diagnostic.categories.') ? key.split('.').pop()! : fallback);

function synthesis(fields: Partial<DiagnosticSynthesis>): DiagnosticSynthesis {
  return { outcome: 'hung', startup: false, stoppedAfter: false, network: 'none', ...fields };
}

describe('diagnostic formats', () => {
  it('writes times and codes', () => {
    expect(formatClock(12_400)).toBe('0:12');
    expect(formatClock(65_000)).toBe('1:05');
    expect(formatCode(0xc0000005)).toBe('0xC0000005');
    expect(formatCode(3)).toBe('0x00000003');
    expect(describeCode(0xc0000135, t)).toBe(
      'test.diagnostic.codeWithMeaning {"code":"0xC0000135","meaning":"test.diagnostic.codes.c0000135"}',
    );
    expect(describeCode(0xc0001234, t)).toBe('0xC0001234');
    expect(describeCode(0, t)).toBe('0');
  });
});

describe('causeSentence', () => {
  it('says why a game never opened', () => {
    expect(causeSentence({ kind: 'prerequisite', prerequisite: 'directx', reason: 'missing' }, t)).toBe(
      'test.cause.missing {"name":"prerequisites.names.directx","installed":"","required":""}',
    );
    expect(causeSentence({ kind: 'library', name: 'steam_api64.dll' }, t)).toBe('test.cause.library {"name":"steam_api64.dll"}');
    expect(causeSentence({ kind: 'library', name: null }, t)).toBe('test.cause.unknownLibrary');
    expect(causeSentence({ kind: 'anti_cheat', name: 'BattlEye' }, t)).toBe('test.cause.antiCheat {"name":"BattlEye"}');
    expect(causeSentence({ kind: 'message', title: 'Error', text: 'No disc.\nTry again.' }, t)).toBe(
      'test.cause.message {"message":"Error: No disc. Try again."}',
    );
  });

  it('replaces the sentence of a test whose game never opened', () => {
    const cause = { kind: 'library', name: 'a.dll' } as const;
    expect(incompleteSentence({ reason: 'not_started', synthesis: synthesis({ outcome: 'no_window', cause }) }, t, tOr)).toBe(
      'test.cause.library {"name":"a.dll"}',
    );
    // the diagnostic does not say that nothing explains the problem
    expect(synthesisSentence(synthesis({ outcome: 'no_window', atMs: 20_000, cause }), t, tOr)).toBe(
      'test.diagnostic.sentence.noWindow {"at":"0:20"}',
    );
  });
});

describe('synthesisSentence', () => {
  it('attributes a hang to the network blocking only with a network sign', () => {
    const sentence = synthesisSentence(
      synthesis({
        atMs: 12_000,
        network: 'probable',
        networkGapMs: 2_000,
        thread: { module: 'WS2_32.dll', function: 'connect', category: 'network' },
      }),
      t,
      tOr,
    );
    expect(sentence).toBe(
      [
        'test.diagnostic.sentence.hung {"at":"0:12"}',
        'test.diagnostic.sentence.networkBefore {"gap":2}',
        'test.diagnostic.sentence.threadWaitsCategory {"where":"WS2_32.dll!connect","category":"network"}',
        'test.diagnostic.sentence.networkCause',
      ].join(' '),
    );
    const coincidence = synthesisSentence(synthesis({ atMs: 8_000, network: 'coincidence', networkGapMs: 4_000 }), t, tOr);
    expect(coincidence).toContain('networkCoincidence {"gap":4}');
    expect(coincidence).not.toContain('networkCause');
  });

  it('gives the probable cause of a graphics wait', () => {
    const sentence = synthesisSentence(
      synthesis({ atMs: 8_000, thread: { module: 'd3d11.dll', category: 'graphics' } }),
      t,
      tOr,
    );
    expect(sentence).toContain('threadWaitsCategory {"where":"d3d11.dll","category":"graphics"}');
    expect(sentence).toContain('test.diagnostic.causes.graphics');
  });

  it('describes a crash at startup with the last line of the log', () => {
    const sentence = synthesisSentence(
      synthesis({
        outcome: 'crashed',
        atMs: 3_000,
        code: 0xc0000135,
        startup: true,
        engine: 'renpy',
        logLine: 'Failed to load mono',
      }),
      t,
      tOr,
    );
    expect(sentence).toContain('crashedAtStartup {"at":"0:03","code":"test.diagnostic.codeWithMeaning');
    expect(sentence).toContain('logLineEngine {"engine":"Ren\'Py","line":"Failed to load mono"}');
    expect(sentence).not.toContain('noCause');
  });

  it('describes a stall at startup in a sandbox restriction, with the refused service', () => {
    const sentence = synthesisSentence(
      synthesis({
        outcome: 'stalled',
        atMs: 2_000,
        durationMs: 33_000,
        startup: true,
        stoppedAfter: true,
        thread: { module: 'RPCRT4.dll', function: 'RpcBindingFromStringBindingW', category: 'sandbox_ipc' },
        service: { id: 'bthserv', name: 'ncalrpc:' },
      }),
      t,
      tOr,
    );
    expect(sentence).toBe(
      [
        'test.diagnostic.sentence.stalledAtStartup {"duration":33,"at":"0:02","until":"0:35"}',
        'test.diagnostic.sentence.stoppedAfterStall',
        'test.diagnostic.sentence.threadWaitsCategory {"where":"RPCRT4.dll!RpcBindingFromStringBindingW","category":"sandbox_ipc"}',
        'test.diagnostic.sentence.service {"service":"bthserv","name":"ncalrpc:"}',
        'test.diagnostic.sentence.notSuspicious',
      ].join(' '),
    );
    const withoutService = synthesisSentence(
      synthesis({ outcome: 'stalled', atMs: 40_000, durationMs: 20_000, thread: { module: 'combase.dll', category: 'sandbox_ipc' } }),
      t,
      tOr,
    );
    expect(withoutService).toContain('sentence.stalled {"duration":20,"at":"0:40","until":"1:00"}');
    expect(withoutService).toContain('sentence.resumedAfterStall');
    expect(withoutService).toContain('test.diagnostic.causes.sandbox_ipc');
    const refused = synthesisSentence(synthesis({ atMs: 9_000, service: { name: '\\RPC Control\\Xyz' } }), t, tOr);
    expect(refused).toContain('serviceRefused');
    expect(refused).not.toContain('noCause');
  });

  it('says when no cause was found', () => {
    expect(synthesisSentence(synthesis({ atMs: 30_000 }), t, tOr)).toBe(
      'test.diagnostic.sentence.hung {"at":"0:30"} test.diagnostic.sentence.noCause',
    );
    expect(synthesisSentence(synthesis({ outcome: 'closed_by_user', atMs: 45_000, code: 0 }), t, tOr)).toBe(
      'test.diagnostic.sentence.closed {"at":"0:45"}',
    );
  });

  it('is the reason of a test whose game crashed or hung', () => {
    const value = synthesis({ atMs: 30_000 });
    expect(incompleteSentence({ reason: 'game_hung', synthesis: value }, t, tOr)).toBe(
      synthesisSentence(value, t, tOr),
    );
    expect(incompleteSentence({ reason: 'game_crashed' }, t, tOr)).toBe('test.incomplete.game_crashed');
  });
});

describe('eventLabel', () => {
  it('labels the events of the timeline', () => {
    expect(eventLabel({ atMs: 0, kind: 'network_blocked' }, t)).toBe('test.diagnostic.events.network_blocked');
    expect(eventLabel({ atMs: 0, kind: 'network_blocked', target: 'api.example.com' }, t)).toBe(
      'test.diagnostic.events.networkTarget {"target":"api.example.com"}',
    );
    expect(eventLabel({ atMs: 0, kind: 'hang_end' }, t)).toBe('test.diagnostic.events.hang_end');
    expect(eventLabel({ atMs: 0, kind: 'exit', program: 'Game.exe', code: 1 }, t)).toBe(
      'test.diagnostic.events.exit {"program":"Game.exe","code":"1"}',
    );
  });
});
