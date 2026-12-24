import { describe, expect, it } from 'vitest';

import type { Download, InstallationView, InstalledPreview } from '$lib/api';

import { installLabel, needsVersionConfirmation } from './installs';

const preview: InstalledPreview = {
  overGame: true,
  partial: true,
  undecided: false,
  dlc: false,
  version: '1.2',
  releaseVersion: '1.3',
  relation: 'newer',
  wrongBase: null,
  files: 2,
  replaced: 1,
  mayCopy: false,
  gameSize: 0,
  roomForCopy: true,
};

describe('needsVersionConfirmation', () => {
  it('asks when the update does not suit the installed version', () => {
    expect(needsVersionConfirmation(null)).toBe(false);
    expect(needsVersionConfirmation(preview)).toBe(false);
    expect(needsVersionConfirmation({ ...preview, relation: 'unknown' })).toBe(false);
    expect(needsVersionConfirmation({ ...preview, relation: 'same' })).toBe(true);
    expect(needsVersionConfirmation({ ...preview, relation: 'older' })).toBe(true);
    expect(needsVersionConfirmation({ ...preview, wrongBase: '1.0' })).toBe(true);
    // a DLC may be named after the installed version
    expect(needsVersionConfirmation({ ...preview, dlc: true, relation: 'same' })).toBe(false);
    // a complete game replaces the installed one, whatever its version
    expect(needsVersionConfirmation({ ...preview, overGame: false, relation: 'older' })).toBe(false);
  });
});

describe('installLabel', () => {
  const download = (id: number, releaseType: Download['releaseType']) => ({ id, releaseType }) as Download;
  const installation = { components: [{ downloadId: 1 }] } as InstallationView;

  it('says what the download is for', () => {
    expect(installLabel(download(1, 'full'), null)).toBe('install.install');
    expect(installLabel(download(1, 'full'), installation)).toBe('install.reinstall');
    expect(installLabel(download(2, 'update_only'), installation)).toBe('update.install');
    expect(installLabel(download(2, 'dlc_only'), installation)).toBe('update.installDlc');
    expect(installLabel(download(2, 'repack'), installation)).toBe('update.installVersion');
  });
});
