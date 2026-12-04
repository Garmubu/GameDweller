// Types mirrored from the Rust backend (serde, camelCase).

export type Theme = 'dark' | 'light' | 'system';
export type Language = 'fr' | 'en';

export interface AppSettings {
  libraryDir: string | null;
  language: Language;
  theme: Theme;
  checkUpdatesOnStartup: boolean;
  allowInstallWithoutTest: boolean;
  sandboxInstallTimeoutSecs: number;
  sandboxRunSecs: number;
  sandboxIdleSecs: number;
  prowlarrUrl: string | null;
}

export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
  logDir: string;
  defaultLibraryDir: string;
}

export interface ActivityEvent {
  id: number;
  timestamp: number;
  kind: string;
  level: 'info' | 'success' | 'warning' | 'error';
  gameId: number | null;
  gameTitle: string | null;
  message: string;
  data: Record<string, unknown> | null;
}
