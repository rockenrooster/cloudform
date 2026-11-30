import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [users, libraries, groups] = await Promise.all([api.users(), api.allLibraries(), api.groups()]);
	return { users, libraries, groups };
};
