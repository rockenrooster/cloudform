import { redirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const me = await api.me(); // signed out: api.ts sends this to /login
	if (me.user.has_totp) redirect(307, '/');
	return { me };
};
