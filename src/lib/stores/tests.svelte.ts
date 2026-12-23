import { testsApi, type TestStatus } from '$lib/api';
import { onEvent } from '$lib/api/events';

/** Isolated tests queued or running, shared by every page. */
const testState = $state({ tests: [] as TestStatus[] });

export function testsOf(gameId: number): TestStatus[] {
  return testState.tests.filter((test) => test.gameId === gameId);
}

/** Loads the current state and follows the backend events. Returns the cleanup function. */
export function trackTests(): () => void {
  void testsApi
    .status()
    .then((tests) => (testState.tests = tests))
    .catch(() => {});
  return onEvent('tests-changed', (tests) => (testState.tests = tests));
}
