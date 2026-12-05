import { listen } from '@tauri-apps/api/event';

import { testsApi, type TestStatus } from '$lib/api';

/** Isolated tests queued or running, shared by every page. */
export const testState = $state({ tests: [] as TestStatus[] });

export function testsOf(gameId: number): TestStatus[] {
  return testState.tests.filter((test) => test.gameId === gameId);
}

/** Loads the current state and follows the backend events. Returns the cleanup function. */
export function trackTests(): () => void {
  void testsApi
    .status()
    .then((tests) => (testState.tests = tests))
    .catch(() => {});
  const subscription = listen<TestStatus[]>('tests-changed', (event) => {
    testState.tests = event.payload;
  });
  return () => {
    void subscription.then((stop) => stop());
  };
}
