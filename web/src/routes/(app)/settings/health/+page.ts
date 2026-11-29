import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => {
	const [report, alerts, settings] = await Promise.all([api.health(), api.alerts(), api.settings()]);
	return { report, alerts, settings };
};
