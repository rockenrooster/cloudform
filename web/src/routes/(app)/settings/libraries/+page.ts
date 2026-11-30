import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [libraries, settings, groups] = await Promise.all([api.allLibraries(), api.settings(), api.groups()]);
	return { libraries, settings, groups };
};
