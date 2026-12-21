import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ depends }) => {
	depends('cf:gallery');
	return { items: (await api.favorites()).items };
};
