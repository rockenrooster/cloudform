import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [sessions, passkeys] = await Promise.all([api.sessions(), api.passkeys()]);
	return { sessions, passkeys };
};
