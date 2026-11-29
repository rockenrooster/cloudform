import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ params }) => {
	const [lib, ...rest] = params.path.split('/').filter(Boolean);
	return { listing: lib ? await api.files(Number(lib), rest.join('/')) : null };
};
