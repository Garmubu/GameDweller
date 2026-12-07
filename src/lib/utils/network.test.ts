import { describe, expect, it } from 'vitest';

import type { NetworkAttempt } from '$lib/api';

import { groupNetworkAttempts, networkAttemptCount } from './network';

function attempt(partial: Partial<NetworkAttempt>): NetworkAttempt {
  return {
    process: 'UNDERTALE.exe',
    path: 'D:\\Games\\Undertale\\UNDERTALE.exe',
    role: 'game',
    parent: null,
    kind: 'dns',
    target: '',
    port: null,
    count: 1,
    firstSeen: null,
    indicator: null,
    directIp: false,
    ...partial,
  };
}

describe('groupNetworkAttempts', () => {
  it('groups by program, programs outside the game first', () => {
    const groups = groupNetworkAttempts([
      attempt({ target: 'api.steampowered.com', count: 2 }),
      attempt({ kind: 'blocked' }),
      attempt({ kind: 'connection', target: '203.0.113.5', port: 443 }),
      attempt({
        process: 'powershell.exe',
        path: 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe',
        role: 'system_tool',
        target: 'pastebin.com',
        indicator: 'paste_site',
      }),
    ]);
    expect(groups.map((group) => group.process)).toEqual(['powershell.exe', 'UNDERTALE.exe']);
    expect(groups[0]?.targets).toEqual([{ label: 'pastebin.com', count: 1, indicator: 'paste_site', directIp: false }]);
    expect(groups[1]?.blocked).toBe(1);
    expect(groups[1]?.targets.map((target) => [target.label, target.count])).toEqual([
      ['api.steampowered.com', 2],
      ['203.0.113.5:443', 1],
    ]);
  });

  it('counts every attempt', () => {
    expect(networkAttemptCount([attempt({ count: 3 }), attempt({ kind: 'blocked' })])).toBe(4);
    expect(networkAttemptCount([])).toBe(0);
  });
});
