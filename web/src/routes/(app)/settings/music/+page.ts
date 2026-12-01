import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [music, settings] = await Promise.all([api.musicAdmin(), api.settings()]);
	return { music, settings };
};
