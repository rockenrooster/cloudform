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

/** Of `paths` in one library, the ones this account may delete (its own; admins: any). */
export async function deletable(library_id: number, paths: string[]) {
	const { refused } = await api.deleteFiles({ library_id, paths, dry_run: true });
	const no = new Set(refused);
	return paths.filter((p) => !no.has(p));
}

/** Why some picked items stay, for the confirmation (read-only folders, someone else's). */
export function staying(readOnly: number, others: number) {
	return (
		(readOnly ? ` ${plural(readOnly, 'item')} in read-only folders will stay where they are.` : '') +
		(others ? ` ${plural(others, 'item')} someone else added will stay too: only they or an admin can delete ${others === 1 ? 'it' : 'them'}.` : '')
	);
}

export const NOT_YOURS = 'You can delete only photos and files you added. An admin can delete the others.';

/** Moves items to their drive's Trash folder: writable libraries only, and only this account's own
 * photos unless it's an admin. */
export async function trashItems(items: ItemSummary[]) {
	const writable = items.filter((it) => isWritable(it.library_id));
	if (!writable.length) {
		toast("These are in read-only folders, so they can't be deleted from Cloudform.", { kind: 'error' });
		return false;
	}
	const mine: ItemSummary[] = [];
	try {
		for (const [library_id, its] of Map.groupBy(writable, (it) => it.library_id)) {
			const ok = new Set(await deletable(library_id, its.map((it) => it.path)));
			mine.push(...its.filter((it) => ok.has(it.path)));
		}
	} catch (e) {
		report(e);
		return false;
	}
	if (!mine.length) {
		toast(NOT_YOURS, { kind: 'error' });
		return false;
	}
	const ok = await confirmDialog({
		title: `Move ${plural(mine.length, 'item')} to the Trash?`,
		body:
			'They go to the Trash folder on their own drive. You can undo this right after, or restore them from the Trash page until they expire.' +
			staying(items.length - writable.length, writable.length - mine.length),
		items: mine.map((it) => ({ name: it.path.split('/').pop() ?? it.path, uid: it.uid, v: it.thumb_v })),
		confirm: `Move ${plural(mine.length, 'item')} to Trash`,
		danger: true
	});
	if (!ok) return false;
	const ids: number[] = [];
	try {
		for (const [library_id, its] of Map.groupBy(mine, (it) => it.library_id)) {
			ids.push(...(await api.deleteFiles({ library_id, paths: its.map((it) => it.path) })).trash_ids);
		}
		trashed(ids, `Moved ${plural(mine.length, 'item')} to the Trash`);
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
