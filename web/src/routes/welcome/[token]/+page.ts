import { api, type ApiError } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async ({ params }) => {
	try {
		return { token: params.token, link: await api.setupLinkInfo(params.token), problem: '' };
	} catch (e) {
		const a = e as ApiError;
		return {
			token: params.token,
			link: null,
			problem: a.error === 'rate_limited' ? 'Too many tries. Wait a little, then open the link again.' : a.message || "This setup link doesn't work."
		};
	}
};
