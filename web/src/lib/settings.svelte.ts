// Settings navigation and the edit-a-copy form used by the admin settings pages.
import { untrack } from 'svelte';
import { invalidateAll } from '$app/navigation';
import { api } from '#lib/api.ts';
import { plural } from '#lib/format.ts';
import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
import type { IconName } from '#lib/components/Icon.svelte';
import type { Settings } from '#lib/types.ts';

export const settingsNav: { href: string; label: string; icon: IconName; desc: string; admin?: boolean }[] = [
	{ href: '/settings/account', label: 'Account', icon: 'user', desc: 'Password, two-step sign-in and where you are signed in' },
	{ href: '/settings/devices', label: 'Devices', icon: 'phone', desc: 'Pair phones and choose where their backups land' },
	{ href: '/settings/libraries', label: 'Libraries', icon: 'hard-drive', desc: 'The folders CloudForm reads and writes', admin: true },
	{ href: '/settings/music', label: 'Music sync', icon: 'music', desc: 'Keep TrueForm phones in step with your music folders', admin: true },
	{ href: '/settings/users', label: 'Users', icon: 'users', desc: 'Family accounts and which folders they see', admin: true },
	{ href: '/settings/groups', label: 'Groups', icon: 'shield', desc: "Keep each family's photos to itself", admin: true },
	{ href: '/settings/immich', label: 'Immich albums', icon: 'album', desc: 'Bring your albums over from Immich', admin: true },
	{ href: '/settings/thumbnails', label: 'Thumbnails', icon: 'image', desc: 'Format, quality and size of grid pictures', admin: true },
	{ href: '/settings/network', label: 'Network', icon: 'globe', desc: 'Public address, reverse proxy, home networks', admin: true },
	{ href: '/settings/backups', label: 'Backups', icon: 'database', desc: 'Backup defaults, nightly snapshots, trash', admin: true },
	{ href: '/settings/updates', label: 'Updates', icon: 'package', desc: 'Version, release notes and updating', admin: true },
	{ href: '/settings/health', label: 'Health', icon: 'activity', desc: 'What needs attention, and diagnostics', admin: true },
	{ href: '/settings/audit', label: 'Audit log', icon: 'file-text', desc: 'Sign-ins and changes', admin: true }
];

const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v));

/** Edit a copy of the server settings; Save sends the whole object back (PUT). */
export function settingsForm(get: () => Settings) {
	let draft = $state(copy(untrack(get)));
	let busy = $state(false);
	let from = JSON.stringify(untrack(get));
	$effect.pre(() => {
		const s = get();
		untrack(() => {
			// Loaded again and still the same (the connection came back, say): what's being edited stays.
			if (JSON.stringify(s) === from) return;
			from = JSON.stringify(s);
			draft = copy(s);
		});
	});
	return {
		get draft() {
			return draft;
		},
		get dirty() {
			return JSON.stringify(draft) !== JSON.stringify(get());
		},
		get busy() {
			return busy;
		},
		reset() {
			draft = copy(get());
		},
		async save(done = 'Settings saved') {
			const keep = draft.trash_retention_days;
			if (
				keep < get().trash_retention_days &&
				!(await confirmDialog({
					title: `Keep deleted files for only ${plural(keep, 'day')}?`,
					body: `Anything in the Trash longer than ${plural(keep, 'day')} is removed for good at the next nightly cleanup, and can't be restored.`,
					confirm: 'Save',
					danger: true
				}))
			)
				return;
			busy = true;
			try {
				await api.saveSettings(copy(draft));
				toast(done);
				await invalidateAll();
			} catch (e) {
				report(e);
			} finally {
				busy = false;
			}
		}
	};
}
export type SettingsForm = ReturnType<typeof settingsForm>;

export const hours = Array.from({ length: 24 }, (_, h) => ({
	value: h,
	label: new Date(2000, 0, 1, h).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
}));
