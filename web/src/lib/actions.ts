// Actions shared by the grid selection bar, the viewer and the pages.
import { invalidateAll } from '$app/navigation';
import { page } from '$app/state';
import { api } from '#lib/api.ts';
import { plural } from '#lib/format.ts';
import { confirmDialog, favs, isFav, report, toast } from '#lib/state.svelte.ts';
import type { ItemSummary } from '#lib/types.ts';

/** Runs `fn` over `items` with at most `n` in flight; returns the errors. */
export async function pool<T>(items: T[], n: number, fn: (t: T) => Promise<unknown>) {
	let i = 0;
	const errors: unknown[] = [];
	const worker = async () => {
		while (i < items.length) {
			const t = items[i++];
			try {
				await fn(t);
			} catch (e) {
				errors.push(e);
			}
		}
	};
	await Promise.all(Array.from({ length: Math.min(n, items.length) }, worker));
	return errors;
}

/** Optimistic: hearts change at once and revert one by one if the server says no. */
export async function setFavorite(items: ItemSummary[], on: boolean) {
	const changed = items.filter((it) => isFav(it) !== on);
	for (const it of changed) favs.set(it.uid, on);
	const errors = await pool(changed, 4, async (it) => {
		try {
			await api.favorite(it.uid, on);
		} catch (e) {
			favs.set(it.uid, !on);
			throw e;
		}
	});
	if (errors.length) report(errors[0]);
}

/** Starts one browser download per URL. */
export async function download(urls: string[]) {
	if (
		urls.length > 10 &&
		!(await confirmDialog({
			title: `Download ${urls.length} files?`,
			body: 'Your browser saves them one at a time and may ask once to allow several downloads.',
			confirm: 'Download'
		}))
	)
		return;
	for (const href of urls) {
		const a = Object.assign(document.createElement('a'), { href, download: '' });
		document.body.append(a);
		a.click();
		a.remove();
		await new Promise((r) => setTimeout(r, 350));
	}
}

export const isWritable = (libraryId: number) => !!page.data.me?.libraries.find((l) => l.id === libraryId)?.writable;

/** Moves items to their drive's Trash folder (writable libraries only). */
export async function trashItems(items: ItemSummary[]) {
	const writable = items.filter((it) => isWritable(it.library_id));
	const skipped = items.length - writable.length;
	if (!writable.length) {
		toast("These are in read-only folders, so they can't be deleted from Cloudform.", { kind: 'error' });
		return false;
	}
	const ok = await confirmDialog({
		title: `Move ${plural(writable.length, 'item')} to the Trash?`,
		body:
			'They go to the Trash folder on their own drive. You can undo this right after, or restore them from the Trash page until they expire.' +
			(skipped ? ` ${plural(skipped, 'item')} in read-only folders will stay where they are.` : ''),
		items: writable.map((it) => ({ name: it.path.split('/').pop() ?? it.path, uid: it.uid, v: it.thumb_v })),
		confirm: `Move ${plural(writable.length, 'item')} to Trash`,
		danger: true
	});
	if (!ok) return false;
	const ids: number[] = [];
	try {
		for (const [library_id, its] of Map.groupBy(writable, (it) => it.library_id)) {
			ids.push(...(await api.deleteFiles({ library_id, paths: its.map((it) => it.path) })).trash_ids);
		}
		trashed(ids, `Moved ${plural(writable.length, 'item')} to the Trash`);
		await invalidateAll();
		return true;
	} catch (e) {
		report(e);
		if (ids.length) await invalidateAll();
		return false;
	}
}

/** The toast after a move to the Trash, with Undo (puts everything back where it was). */
export function trashed(ids: number[], text: string) {
	if (!ids.length) return;
	toast(text, {
		ms: 12_000,
		action: {
			label: 'Undo',
			run: async () => {
				const errors = await pool(ids, 4, (id) => api.restore(id));
				await invalidateAll();
				if (errors.length) report(errors[0]);
				else toast(`Put back ${plural(ids.length, 'item')}`);
			}
		}
	});
}

export async function copyText(text: string) {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		toast("Couldn't copy. Select the text and copy it yourself.", { kind: 'error' });
		return false;
	}
}
