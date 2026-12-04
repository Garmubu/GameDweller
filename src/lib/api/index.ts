import { call } from './core';
import type { AppInfo, AppSettings } from './types';

export { ApiError, call, toApiError } from './core';
export type * from './types';

export const appApi = {
  info: () => call<AppInfo>('app_info'),
  openLogFolder: () => call<void>('open_log_folder'),
};

export const settingsApi = {
  get: () => call<AppSettings>('get_settings'),
  update: (settings: AppSettings) => call<AppSettings>('update_settings', { settings }),
};
