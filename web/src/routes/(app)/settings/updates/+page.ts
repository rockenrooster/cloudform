import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [status, settings] = await Promise.all([api.updates(), api.settings()]);
	return { status, settings };
};
