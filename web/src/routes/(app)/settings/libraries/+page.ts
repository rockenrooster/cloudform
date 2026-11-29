import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [libraries, settings] = await Promise.all([api.libraries(), api.settings()]);
	return { libraries, settings };
};
