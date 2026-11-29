import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ url }) => {
	const limit = Math.min(5000, Number(url.searchParams.get('limit')) || 200);
	return { entries: await api.audit(limit), limit };
};
