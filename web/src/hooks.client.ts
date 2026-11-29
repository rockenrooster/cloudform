import type { HandleClientError } from '@sveltejs/kit/hooks';
import { ApiError } from '#lib/api.ts';

// Turn thrown ApiErrors into the plain-words message and stable code the error pages show.
export const handleError: HandleClientError = ({ kind, error }) => {
	if (error instanceof ApiError) return { status: error.status || 503, message: error.message, code: error.error };
	if (kind === 'framework') {
		return error.status === 404 ? { message: "This page doesn't exist.", code: 'not_found' } : {};
	}
	console.error(error);
	return { message: 'Something went wrong in the app. Reload the page and try again.', code: 'internal' };
};
