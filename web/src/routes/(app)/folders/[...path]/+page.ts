import { redirect } from '@sveltejs/kit';
import type { PageLoad } from './$types';

// Folders became part of Files: old links and bookmarks land in the same folder there.
export const load: PageLoad = ({ params }) => {
	redirect(308, `/files${params.path ? `/${params.path.split('/').map(encodeURIComponent).join('/')}` : ''}`);
};
