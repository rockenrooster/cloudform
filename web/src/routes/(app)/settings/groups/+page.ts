import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [groups, users, libraries] = await Promise.all([api.groups(), api.users(), api.allLibraries()]);
	return { groups, users, libraries };
};
