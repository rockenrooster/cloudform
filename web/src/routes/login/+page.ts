import { redirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

/** Only same-site paths, so `?next=` can't send people to another site. */
const safeNext = (raw: string | null) => (raw && /^\/(?![/\\])/.test(raw) ? raw : '/');

export const load: PageLoad = async ({ url }) => {
	const info = await api.info();
	if (info.needs_setup) redirect(307, '/setup');
	const next = safeNext(url.searchParams.get('next'));
	const me = await api.me({ noRedirect: true }).catch(() => null);
	if (me) redirect(307, next);
	return { info, next };
};
