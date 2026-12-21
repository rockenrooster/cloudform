import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ params, depends }) => {
	depends('cf:gallery');
	return { detail: await api.album(params.id) };
};
