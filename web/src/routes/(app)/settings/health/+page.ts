import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [report, alerts] = await Promise.all([api.health(), api.alerts()]);
	return { report, alerts };
};
