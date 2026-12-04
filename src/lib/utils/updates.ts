import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';

/** Returns the available update, or `null` when GameDweller is up to date. */
export async function checkForUpdate(): Promise<Update | null> {
  return check({ timeout: 15_000 });
}

/** Downloads and installs an update, then restarts the application. */
export async function installUpdate(update: Update): Promise<void> {
  await update.downloadAndInstall();
  await relaunch();
}
