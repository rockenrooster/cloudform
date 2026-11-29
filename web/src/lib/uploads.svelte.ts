// Upload queue for the Files view. Keeps running while you browse other pages.
import { invalidateAll } from '$app/navigation';
import { uploadFile } from '#lib/api.ts';

export type Upload = {
	id: number;
	name: string;
	size: number;
	sent: number;
	state: 'queued' | 'uploading' | 'done' | 'error' | 'cancelled';
	error?: string;
	file: File;
	library_id: number;
	dir: string;
	ctrl?: AbortController;
};

export const uploads = $state<Upload[]>([]);
let running = 0;
let nextId = 0;
let refreshTimer = 0;

export function enqueue(files: Iterable<File>, library_id: number, dir: string) {
	for (const file of files) uploads.push({ id: ++nextId, name: file.name, size: file.size, sent: 0, state: 'queued', file, library_id, dir });
	pump();
}

function pump() {
	while (running < 2) {
		const u = uploads.find((x) => x.state === 'queued');
		if (!u) return;
		run(u);
	}
}

async function run(u: Upload) {
	running++;
	u.state = 'uploading';
	u.ctrl = new AbortController();
	try {
		await uploadFile(u.library_id, u.dir, u.file, (n) => (u.sent = n), u.ctrl.signal);
		u.state = 'done';
		clearTimeout(refreshTimer);
		refreshTimer = window.setTimeout(() => invalidateAll(), 600);
	} catch (e) {
		if ((e as Error).name === 'AbortError') u.state = 'cancelled';
		else {
			u.state = 'error';
			u.error = (e as Error).message;
		}
	} finally {
		running--;
		pump();
	}
}

export function cancel(u: Upload) {
	if (u.state === 'queued') u.state = 'cancelled';
	else u.ctrl?.abort();
}

export function retry(u: Upload) {
	Object.assign(u, { state: 'queued', sent: 0, error: undefined });
	pump();
}

export function clearFinished() {
	for (let i = uploads.length - 1; i >= 0; i--) if (uploads[i].state === 'done' || uploads[i].state === 'cancelled') uploads.splice(i, 1);
}

export const activeUploads = () => uploads.filter((u) => u.state === 'queued' || u.state === 'uploading').length;
