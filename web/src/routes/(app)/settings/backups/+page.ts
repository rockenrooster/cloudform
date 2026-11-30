import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [settings, libraries] = await Promise.all([api.settings(), api.allLibraries()]);
	return { settings, libraries };
};
