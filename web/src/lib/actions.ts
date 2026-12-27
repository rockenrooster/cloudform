// Actions shared by the grid selection bar, the viewer and the pages.
import { invalidateAll } from '$app/navigation';
import { page } from '$app/state';
import { api, mediaZipUrl, originalUrl } from '#lib/api.ts';
import { plural } from '#lib/format.ts';
import { confirmDialog, favs, isFav, latest, noteEdited, report, toast } from '#lib/state.svelte.ts';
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

// ---- Turning photos the right way up ----

/** Kinds of file that turn without being re-encoded (EXIF Orientation, HEIF `irot`, a track's matrix). */
const ROTATABLE = ['image/jpeg', 'image/heic', 'image/heif', 'image/avif', 'video/mp4', 'video/quicktime', 'video/3gpp'];

/** This account may edit photos: admins, and accounts an admin let. */
export const canEditPhotos = () => !!(page.data.me?.user.is_admin || page.data.me?.user.can_edit_photos);

/** Can this one be turned here (its kind, its folder, this account)? */
export const canRotate = (it: ItemSummary) => ROTATABLE.includes(it.mime) && isWritable(it.library_id) && canEditPhotos();

const newOp = () => crypto.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;

/** Turns one item on the PC; the item as it is now, which every grid and viewer then shows. */
export async function rotate(it: ItemSummary, degrees: number) {
	const now = await api.rotate(it.uid, degrees, newOp());
	noteEdited(it, now);
	return now;
}

/** Turns the picked items `degrees` clockwise (those that can be), two at a time. */
export async function rotateItems(items: ItemSummary[], degrees: number) {
	const can = items.filter(canRotate);
	if (!can.length) {
		toast("These can't be turned here: only JPEG, HEIC and AVIF photos and MP4 or MOV videos in folders CloudForm can change.", { kind: 'error' });
		return;
	}
	const errors = await pool(can, 2, (it) => rotate(it, degrees));
	const done = can.length - errors.length;
	const skipped = items.length - can.length;
	if (errors.length) report(errors[0]);
	if (done) toast(`Turned ${plural(done, 'item')}${skipped ? `. ${plural(skipped, 'item')} can't be turned here.` : '.'}`);
}

/** Starts a browser download. */
export function download(href: string) {
	const a = Object.assign(document.createElement('a'), { href, download: '' });
	document.body.append(a);
	a.click();
	a.remove();
}

/** Downloads originals: one as it is, several as one zip (called `name`, or after what's in it). */
export async function downloadItems(items: ItemSummary[], name?: string) {
	if (items.length === 1) return download(originalUrl(items[0].uid, true, latest(items[0]).thumb_v));
	try {
		const { ticket } = await api.zip({ uids: items.map((it) => it.uid), name });
		download(mediaZipUrl(ticket));
	} catch (e) {
		report(e);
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
		toast("These are in read-only folders, so they can't be deleted from CloudForm.", { kind: 'error' });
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
