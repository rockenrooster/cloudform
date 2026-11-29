import { redirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import type { LayoutLoad } from './$types';

export const load: LayoutLoad = async () => {
	const info = await api.info();
	if (info.needs_setup) redirect(307, '/setup');
	// A 401 here redirects to /login?next=… (thrown by api.ts).
	const [me, alerts] = await Promise.all([api.me(), api.alerts().catch(() => [])]);
	return { info, me, alerts };
};
