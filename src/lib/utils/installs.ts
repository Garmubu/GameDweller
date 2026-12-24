import type { Download, InstallationView, InstalledPreview } from '$lib/api';

/** Whether the user must confirm that an update or a DLC suits the installed version. */
export function needsVersionConfirmation(installed: InstalledPreview | null): boolean {
  if (!installed?.overGame) return false;
  if (installed.wrongBase !== null) return true;
  return !installed.dlc && (installed.relation === 'older' || installed.relation === 'same');
}

/** Key of the text of the button that installs a download. */
export function installLabel(download: Download, installation: InstallationView | null): string {
  if (!installation) return 'install.install';
  if (installation.components.some((component) => component.downloadId === download.id)) return 'install.reinstall';
  if (download.releaseType === 'update_only') return 'update.install';
  if (download.releaseType === 'dlc_only') return 'update.installDlc';
  return 'update.installVersion';
}
