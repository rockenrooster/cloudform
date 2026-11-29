import { redirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const info = await api.info();
	if (!info.needs_setup) redirect(307, '/');
	return { info };
};
