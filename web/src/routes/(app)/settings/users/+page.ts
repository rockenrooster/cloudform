import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [users, libraries] = await Promise.all([api.users(), api.libraries()]);
	return { users, libraries };
};
