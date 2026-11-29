import { redirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import type { LayoutLoad } from './$types';

export const load: LayoutLoad = async () => {
	const info = await api.info();
	if (info.needs_setup) redirect(307, '/setup');
	// A 401 here redirects to /login?next=… (thrown by api.ts).
	const me = await api.me();
	// Every account signs in with an authenticator app; one that has none yet sets it up first.
	if (!me.user.has_totp) redirect(307, '/two-step');
	const alerts = await api.alerts().catch(() => []);
	return { info, me, alerts };
};
