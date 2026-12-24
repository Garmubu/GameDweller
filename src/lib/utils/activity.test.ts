import { describe, expect, it } from 'vitest';

import type { ActivityEvent } from '$lib/api';

import { describeActivity, reportOf } from './activity';

const t = (key: string, params?: Record<string, string | number>) =>
  params ? `${key} ${JSON.stringify(params)}` : key;
const tOr = (key: string, fallback: string) => (key === 'errors.install_password' ? 'password' : fallback);

function event(kind: ActivityEvent['kind'], data: Record<string, unknown> | null): ActivityEvent {
  return {
    id: 1,
    timestamp: 0,
    kind,
    level: 'info',
    gameId: 3,
    gameTitle: 'Hades',
    message: 'raw message',
    data,
  };
}

describe('describeActivity', () => {
  it('builds sentences from the event data', () => {
    expect(describeActivity(event('game_added', { title: 'Hades' }), t, tOr)).toBe(
      'activity.message.game_added {"title":"Hades"}',
    );
    expect(describeActivity(event('static_analysis', { release: 'Hades-GRP', verdict: 'suspicious' }), t, tOr)).toBe(
      'activity.message.static_analysis {"release":"Hades-GRP","verdict":"verdict.static.suspicious"}',
    );
    expect(describeActivity(event('installation', { title: 'Hades', code: 'install_password', error: 'x' }), t, tOr)).toBe(
      'activity.message.installation_failed {"title":"Hades","error":"password"}',
    );
    expect(describeActivity(event('installation', { title: 'Hades', cancelled: true }), t, tOr)).toBe(
      'activity.message.installation_cancelled {"title":"Hades"}',
    );
    expect(
      describeActivity(event('installation', { title: 'Hades', dropped: ['Wrapper\\Visit us.url', 'site.html'] }), t, tOr),
    ).toBe('activity.message.installation_dropped {"title":"Hades","files":"Visit us.url, site.html"}');
    expect(
      describeActivity(event('sandbox_test', { release: 'Hades-GRP', verdict: 'nothing_detected', shortened: true }), t, tOr),
    ).toBe('activity.message.sandbox_test_shortened {"release":"Hades-GRP","verdict":"verdict.sandbox.nothing_detected"}');
    expect(
      describeActivity(event('sandbox_test', { release: 'Hades-GRP', verdict: 'incomplete', incomplete: 'no_executable' }), t, tOr),
    ).toBe('activity.message.sandbox_test_incomplete {"release":"Hades-GRP","reason":"test.incomplete.no_executable"}');
  });

  it('describes the updates of an installed game', () => {
    const update = { title: 'Hades', release: 'Hades.Update-GRP', action: 'updated', carriedOver: [], notApplied: [] };
    expect(describeActivity(event('installation', update), t, tOr)).toBe(
      'activity.message.installation_updated {"title":"Hades","release":"Hades.Update-GRP"}',
    );
    const replaced = { ...update, action: 'replaced', carriedOver: ['slot1.sav'], notApplied: ['Crack/a.dll'] };
    expect(describeActivity(event('installation', replaced), t, tOr)).toBe(
      'activity.message.installation_replaced {"title":"Hades","release":"Hades.Update-GRP"} ' +
        'activity.message.installation_carriedOver {"count":1,"files":"slot1.sav"} ' +
        'activity.message.installation_notApplied {"count":1,"files":"Crack/a.dll"}',
    );
    expect(describeActivity(event('installation', { title: 'Hades', action: 'rolled_back', version: '1.2' }), t, tOr)).toBe(
      'activity.message.installation_rolled_back {"title":"Hades","version":"1.2"}',
    );
  });

  it('describes indexer changes, excluded files and errors', () => {
    expect(describeActivity(event('indexer_changed', { action: 'added', name: 'Local' }), t, tOr)).toBe(
      'activity.message.indexer_added {"name":"Local"}',
    );
    expect(
      describeActivity(event('indexer_changed', { action: 'prowlarr_sync', added: 2, updated: 1, removed: 0 }), t, tOr),
    ).toBe('activity.message.prowlarr_sync {"added":2,"updated":1,"removed":0}');
    expect(describeActivity(event('release_sent', { release: 'Hades-GRP', excluded: ['a.lnk', 'b.scr'] }), t, tOr)).toBe(
      'activity.message.files_excluded {"release":"Hades-GRP","count":2}',
    );
    expect(describeActivity(event('release_sent', { release: 'Hades-GRP', protection: 'probable' }), t, tOr)).toBe(
      'activity.message.release_protected {"release":"Hades-GRP","protection":"protection.probable"}',
    );
    expect(describeActivity(event('uninstallation', { title: 'Hades', freed: 1536 }), t, tOr, 'fr')).toBe(
      'activity.message.uninstallation {"title":"Hades","size":"1,5 Ko"}',
    );
    expect(describeActivity(event('uninstallation', { title: 'Hades', uninstallerError: 'exit code 2' }), t, tOr)).toBe(
      'activity.message.uninstaller_failed {"title":"Hades","error":"exit code 2"}',
    );
    expect(describeActivity(event('game_removed', { title: 'Hades', freed: 0, deleted: true }), t, tOr)).toBe(
      'activity.message.game_removed_deleted {"title":"Hades","size":"0 B"}',
    );
    expect(describeActivity(event('game_removed', { title: 'Hades' }), t, tOr)).toBe(
      'activity.message.game_removed {"title":"Hades"}',
    );
    expect(describeActivity(event('error', { code: 'install_password' }), t, tOr)).toBe('password');
    expect(describeActivity(event('error', { code: 'unknown_code' }), t, tOr)).toBe('raw message');
  });

  it('falls back to the recorded message', () => {
    expect(describeActivity(event('indexer_changed', null), t, tOr)).toBe('raw message');
    expect(describeActivity(event('search', {}), t, tOr)).toBe('raw message');
  });

  it('finds the attached report', () => {
    expect(reportOf(event('sandbox_test', { reportId: 9 }))).toBe(9);
    expect(reportOf(event('sandbox_test', null))).toBeNull();
  });
});
