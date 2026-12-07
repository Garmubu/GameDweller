import { describe, expect, it } from 'vitest';

import { archiveFormat, incompleteSentence, isCompleteTest } from './testing';

const t = (key: string, params?: Record<string, string | number>) =>
  params ? `${key} ${JSON.stringify(params)}` : key;
const tOr = (key: string, fallback: string) => (key === 'errors.install_password' ? 'password' : fallback);

describe('isCompleteTest', () => {
  it('only counts tests that ran the game', () => {
    expect(isCompleteTest('nothing_detected')).toBe(true);
    expect(isCompleteTest('suspicious')).toBe(true);
    expect(isCompleteTest('incomplete')).toBe(false);
    expect(isCompleteTest('error')).toBe(false);
    expect(isCompleteTest('running')).toBe(false);
    expect(isCompleteTest(null)).toBe(false);
  });
});

describe('incompleteSentence', () => {
  it('names the archive format of an extraction failure', () => {
    expect(archiveFormat('D:\\dl\\Hollow.Knight.v1.5.78.rar')).toBe('RAR');
    expect(archiveFormat('game.part02.rar')).toBe('RAR');
    expect(archiveFormat('game.7z.001')).toBe('7z');
    expect(archiveFormat('webcache.zip')).toBe('ZIP');
    expect(
      incompleteSentence(
        { reason: 'install_failed', code: 'install_archive', path: 'D:\\dl\\Game.rar', detail: 'bad header' },
        t,
        tOr,
      ),
    ).toBe('test.incomplete.archive {"format":"RAR","message":"bad header"}');
  });

  it('translates the other reasons', () => {
    expect(incompleteSentence({ reason: 'install_failed', code: 'install_password', message: 'x' }, t, tOr)).toBe(
      'test.incomplete.install_failed {"error":"password"}',
    );
    expect(incompleteSentence({ reason: 'no_executable' }, t, tOr)).toBe('test.incomplete.no_executable');
    expect(incompleteSentence({ reason: 'run_failed', runError: 'cannot start' }, t, tOr)).toBe(
      'test.incomplete.run_failed {"message":"cannot start"}',
    );
  });
});
