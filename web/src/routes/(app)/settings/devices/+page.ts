import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ parent }) => {
	const { me } = await parent();
	// Admins at home pick backup folders for everyone's phones, so they get every library.
	const [devices, libraries] = await Promise.all([api.devices(), me?.user.is_admin && me.home ? api.allLibraries() : (me?.libraries ?? [])]);
	return { devices, libraries };
};
