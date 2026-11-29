import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// The Cloudform server (or `npm run mock`) listens here in development.
const server = 'http://127.0.0.1:8420';
// Regex keys: a plain '/s' prefix would also catch /settings, /search, /setup and /shares.
const proxy = { '/api': server, '^/s/': server, '^/app(/|$)': server, '/health': server };

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// Pure SPA: the Rust server serves build/index.html for every non-API path.
			adapter: adapter({ fallback: 'index.html' }),
			// Emitted as a <meta> CSP in index.html, with the hash of SvelteKit's boot script.
			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['self'],
					'script-src': ['self'],
					'style-src': ['self', 'unsafe-inline'],
					'img-src': ['self', 'data:', 'blob:'],
					'media-src': ['self', 'blob:'],
					'connect-src': ['self'],
					'font-src': ['self'],
					'object-src': ['none'],
					'base-uri': ['self'],
					'form-action': ['self']
				}
			}
		})
	],
	server: { proxy },
	preview: { proxy }
});
