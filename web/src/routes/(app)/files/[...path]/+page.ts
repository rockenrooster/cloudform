import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

// Files: every library as folders. A photo library also brings its gallery listing (subfolder
// covers, and the photos the gallery knows) so its photos open in the full viewer.
export const load: PageLoad = async ({ params, parent }) => {
	const [lib, ...rest] = params.path.split('/').filter(Boolean);
	if (!lib) return { listing: null, folder: null, roots: await api.folders().catch(() => null) };
	const id = Number(lib);
	const path = rest.join('/');
	const { me } = await parent();
	const photos = me?.libraries.find((l) => l.id === id)?.kind !== 'files';
	const [listing, folder] = await Promise.all([api.files(id, path), photos ? api.folders(id, path).catch(() => null) : null]);
	return { listing, folder, roots: null };
};
