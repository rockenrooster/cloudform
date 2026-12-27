// Actions shared by the grid selection bar, the viewer and the pages.
import { invalidateAll } from '$app/navigation';
import { page } from '$app/state';
import { api, mediaZipUrl, originalUrl, type ApiError } from '#lib/api.ts';
import { fmtNum, plural } from '#lib/format.ts';
import { confirmDialog, dismissToast, favs, isFav, latest, noteEdited, report, retoast, toast } from '#lib/state.svelte.ts';
import type { DeleteStopped, ItemSummary } from '#lib/types.ts';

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

/** What a page does about files that went to the Trash (its selection, the viewer), before it's read again. */
type Gone<X> = (went: X[]) => unknown;

/** Moves items to their drive's Trash folder, once that's confirmed: writable libraries only, and only this
 * account's own photos unless it's an admin. */
export async function trashItems(items: ItemSummary[], gone: Gone<ItemSummary>) {
	const writable = items.filter((it) => isWritable(it.library_id));
	if (!writable.length) {
		toast("These are in read-only folders, so they can't be deleted from CloudForm.", { kind: 'error' });
		return;
	}
	const mine: ItemSummary[] = [];
	try {
		for (const [library_id, its] of Map.groupBy(writable, (it) => it.library_id)) {
			const ok = new Set(await deletable(library_id, its.map((it) => it.path)));
			mine.push(...its.filter((it) => ok.has(it.path)));
		}
	} catch (e) {
		report(e);
		return;
	}
	if (!mine.length) {
		toast(NOT_YOURS, { kind: 'error' });
		return;
	}
	const one = mine.length === 1;
	const ok = await confirmDialog({
		title: `Move ${one ? `this ${mine[0].kind === 'video' ? 'video' : 'photo'}` : plural(mine.length, 'item')} to the Trash?`,
		body:
			(one
				? 'It goes to the Trash folder on its own drive. You can undo this right after, or restore it from the Trash page until it expires.'
				: 'They go to the Trash folder on their own drive. You can undo this right after, or restore them from the Trash page until they expire.') +
			staying(items.length - writable.length, writable.length - mine.length),
		items: mine.map((it) => ({ name: it.path.split('/').pop() ?? it.path, uid: it.uid, v: it.thumb_v })),
		confirm: one ? 'Move to Trash' : `Move ${plural(mine.length, 'item')} to Trash`,
		danger: true
	});
	if (ok) await moveToTrash(mine.map((it) => ({ library_id: it.library_id, path: it.path, of: it })), gone);
}

/** How many files go to the Trash with one request. More than that, and a toast says how far it is. */
const AT_ONCE = 100;

function howFar(total: number, say: (done: string, total: string) => string) {
	const text = (n: number) => say(fmtNum(n), fmtNum(total));
	const id = total > AT_ONCE ? toast(text(0), { ms: 0 }) : 0;
	return { at: (n: number) => retoast(id, text(n)), end: () => dismissToast(id) };
}

/** Moves files (`of`: what each one is to the page) to their drive's Trash, with an Undo. When one can't go (it's open
 * in another program, say) that's the end of it, but those before it went: they can be undone all the same. */
export async function moveToTrash<X>(files: { library_id: number; path: string; of: X }[], gone: Gone<X>) {
	const ids: number[] = [];
	const went: X[] = [];
	const far = howFar(files.length, (n, all) => `Moving ${n} of ${all} to the Trash…`);
	let part: typeof files = [];
	try {
		for (const [library_id, its] of Map.groupBy(files, (f) => f.library_id)) {
			for (let i = 0; i < its.length; i += AT_ONCE) {
				part = its.slice(i, i + AT_ONCE);
				ids.push(...(await api.deleteFiles({ library_id, paths: part.map((f) => f.path) })).trash_ids);
				went.push(...part.map((f) => f.of));
				far.at(went.length);
			}
		}
	} catch (e) {
		const before = (e as ApiError).detail as DeleteStopped | undefined;
		ids.push(...(before?.trash_ids ?? []));
		went.push(...part.slice(0, before?.done ?? 0).map((f) => f.of));
		report(e);
	}
	far.end();
	const some = went.length < files.length ? `${fmtNum(went.length)} of ` : '';
	if (ids.length) undoable(ids, `Moved ${some}${plural(files.length, 'item')} to the Trash`);
	await gone(went);
	await invalidateAll();
}

/** The toast after a move to the Trash, with Undo (puts everything back where it was). */
function undoable(ids: number[], text: string) {
	toast(text, {
		ms: 12_000,
		action: {
			label: 'Undo',
			run: async () => {
				const far = howFar(ids.length, (n, all) => `Putting back ${n} of ${all}…`);
				let n = 0;
				const errors = await pool(ids, 4, async (id) => {
					await api.restore(id);
					far.at(++n);
				});
				far.end();
				await invalidateAll();
				if (errors.length) report(errors[0]);
				if (n) toast(`Put back ${n < ids.length ? `${fmtNum(n)} of ` : ''}${plural(ids.length, 'item')}`);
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
