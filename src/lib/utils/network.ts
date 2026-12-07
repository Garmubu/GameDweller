import type { NetworkAttempt, NetworkRole } from '$lib/api';

/** Destination of a program, as listed in the report. */
export interface NetworkTarget {
  /** Name, or `address:port`. */
  label: string;
  count: number;
  indicator: string | null;
  directIp: boolean;
}

/** Network attempts of one program. */
export interface NetworkGroup {
  process: string;
  path: string;
  role: NetworkRole;
  /** Program that started it, when known. */
  parent: string | null;
  targets: NetworkTarget[];
  /** Accesses blocked by Sandboxie whose destination is unknown. */
  blocked: number;
}

/** Programs outside the game first: they matter most. */
const ROLE_ORDER: NetworkRole[] = ['system_tool', 'temp_program', 'other', 'game'];

/** Groups the network attempts of a test by program. */
export function groupNetworkAttempts(attempts: NetworkAttempt[]): NetworkGroup[] {
  const groups = new Map<string, NetworkGroup>();
  for (const attempt of attempts) {
    const key = attempt.path.toLowerCase();
    let group = groups.get(key);
    if (!group) {
      group = {
        process: attempt.process,
        path: attempt.path,
        role: attempt.role,
        parent: attempt.parent ?? null,
        targets: [],
        blocked: 0,
      };
      groups.set(key, group);
    }
    group.parent ??= attempt.parent ?? null;
    if (attempt.kind === 'blocked' || attempt.target === '') {
      group.blocked += attempt.count;
      continue;
    }
    const label = attempt.port !== null ? `${attempt.target}:${attempt.port}` : attempt.target;
    const known = group.targets.find((target) => target.label === label);
    if (known) {
      known.count += attempt.count;
      known.indicator ??= attempt.indicator;
      known.directIp ||= attempt.directIp;
    } else {
      group.targets.push({ label, count: attempt.count, indicator: attempt.indicator, directIp: attempt.directIp });
    }
  }
  return [...groups.values()].sort(
    (a, b) => ROLE_ORDER.indexOf(a.role) - ROLE_ORDER.indexOf(b.role) || a.process.localeCompare(b.process),
  );
}

/** Number of attempts (the "network" figure of the report). */
export function networkAttemptCount(attempts: NetworkAttempt[]): number {
  return attempts.reduce((total, attempt) => total + attempt.count, 0);
}
