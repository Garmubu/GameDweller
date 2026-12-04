import { redirect } from '@sveltejs/kit';

import { resolve } from '$app/paths';

// The application opens on the Discover tab.
export function load(): never {
  redirect(307, resolve('/discover'));
}
