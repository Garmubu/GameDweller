import { listen } from '@tauri-apps/api/event';

import type {
  Download,
  GameRunning,
  InstallFinished,
  InstallStatus,
  PrerequisiteProgress,
  ScanReport,
  TestStatus,
  UpdateStatus,
} from './types';

/** Events sent by the application (see `src-tauri/src/events.rs`) and their payloads. */
interface AppEvents {
  'library-changed': number | null;
  'downloads-changed': Download[] | null;
  'security-changed': number;
  'install-progress': InstallStatus;
  'install-finished': InstallFinished;
  'game-running': GameRunning;
  'game-released': { id: number; title: string };
  'update-found': { id: number; title: string; version: string };
  'updates-changed': UpdateStatus;
  'indexers-changed': number;
  'definitions-indexed': null;
  'scan-changed': ScanReport;
  'tests-changed': TestStatus[];
  'sandboxie-changed': null;
  'prerequisites-changed': PrerequisiteProgress | null;
}

/** Follows an event of the application. Returns the function that stops following it. */
export function onEvent<Name extends keyof AppEvents>(
  name: Name,
  handler: (payload: AppEvents[Name]) => void,
): () => void {
  const subscription = listen<AppEvents[Name]>(name, (event) => handler(event.payload));
  return () => void subscription.then((stop) => stop());
}
