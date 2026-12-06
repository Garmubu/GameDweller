import { describe, expect, it } from 'vitest';

import { clampStep, rememberStep, SETUP_STEP_KEY, SETUP_STEPS, storedStep } from './setup';

function memoryStorage(): Storage {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
    clear: () => values.clear(),
    key: () => null,
    get length() {
      return values.size;
    },
  };
}

describe('first-launch assistant', () => {
  it('lists the steps of the plan', () => {
    expect(SETUP_STEPS).toEqual(['welcome', 'client', 'games', 'indexers', 'sandboxie']);
  });

  it('keeps a step inside the assistant', () => {
    expect(clampStep('2')).toBe(2);
    expect(clampStep(null)).toBe(0);
    expect(clampStep('abc')).toBe(0);
    expect(clampStep(-3)).toBe(0);
    expect(clampStep(99)).toBe(SETUP_STEPS.length - 1);
  });

  it('resumes where it was closed', () => {
    const storage = memoryStorage();
    expect(storedStep(storage)).toBe(0);
    rememberStep(3, storage);
    expect(storage.getItem(SETUP_STEP_KEY)).toBe('3');
    expect(storedStep(storage)).toBe(3);
  });

  it('starts over when the storage fails', () => {
    const broken = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('denied');
      },
    };
    expect(storedStep(broken)).toBe(0);
    expect(() => rememberStep(2, broken)).not.toThrow();
    expect(storedStep(null)).toBe(0);
  });
});
