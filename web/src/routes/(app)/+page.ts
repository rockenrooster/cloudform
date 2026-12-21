import { api } from '#lib/api.ts';
import type { MediaKind } from '#lib/types.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ url, depends }) => {
	depends('cf:gallery');
	const device = Number(url.searchParams.get('device')) || null;
	const kind = (['image', 'video'].includes(url.searchParams.get('kind') ?? '') ? url.searchParams.get('kind') : null) as MediaKind | null;
	const [{ buckets }, devices] = await Promise.all([api.buckets({ device, kind }), api.devices().catch(() => [])]);
	return { buckets, device, kind, devices };
};
