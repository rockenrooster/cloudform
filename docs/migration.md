# Moving to CloudForm

Only your albums move over. CloudForm reads your photo folders where they are (read-only, if you
like), so the library needs no copying, and Immich and Syncthing keep running beside it until you
switch them off.

| What | How |
| --- | --- |
| Photo library | Add its folders as read-only libraries: CloudForm reads them in place |
| Immich albums | Settings → Immich albums brings them over |
| Phone backup (Syncthing) | Pair the phones once you trust CloudForm |
| Files and share links (Nextcloud) | Optional, at the end |

Favorites, faces and Immich's share links don't carry over. Never point an early build at the only
copy of anything.

## Trying it out

1. Run `Cloudform-Setup.exe` from the latest release. It isn't code-signed yet, so SmartScreen may
   ask first: More info → Run anyway. The browser opens the setup page: create your account and set
   up the authenticator app.
2. Add your photo folders as **read-only** libraries (writable off). The gallery, timeline and
   share links show everything, and CloudForm can't change a file there. Settings → Health shows the
   first scan's progress.
3. Once the scan is done, bring the albums over ([Albums from Immich](#albums-from-immich)).
4. To try phone backup too, add a new, empty folder (for example `D:\Cloudform-trial`) as the
   **writable** library phones back up into. Phones copy their photos into it once, which tests
   backup end to end and leaves Syncthing's folders alone. It needs room for one more copy of the
   phones' photos. Phones only skip files already in their own backup library, so don't point them
   at Syncthing's folder yet: CloudForm's new files there would sync back to the phone, or count as
   local changes that Syncthing's "Revert" deletes.
5. Pair a phone: install the app from `http://<PC address>:8420/app` (or the APK on the release
   page), then scan the code from Settings → Devices → Pair a phone. Pick the phone folders and
   follow the battery checklist.
6. Check: the albums match Immich's; the app's Backup screen counts up to everything; spot-check
   photos and videos in the trial folder; share a photo and open the link on another phone; restart
   the PC (the service and the tray icon come back by themselves); Health shows no problems.
7. Try a mistaken picture: take one, let it back up, open it in the CloudForm app and tap the bin
   at the top. Its PC copy lands in the Trash (restore it from the Trash page), and Android asks
   before moving the phone's copy to its own trash. The bin shows only on photos that phone backed
   up and works for 30 days after the backup; anything else is deleted from a browser, into the
   same Trash. Family accounts can delete only what they added; you, as admin, anything.
8. Don't use Free up space on the phone during the trial.

## Install

1. Download `Cloudform-Setup.exe` from the latest release and run it. It installs the service (it
   starts with Windows), opens the firewall for phones, adds the tray icon, and opens the setup page.
2. In the setup page: name the server, add your photo folders as libraries (for example `D:\Media`),
   create your account and set up the authenticator app (every account uses one). Read-only is
   enough for everything but phone backup, which needs one writable library.
3. The service runs as `NT SERVICE\Cloudform`. If the setup page says it can't read or write a
   folder, run the command it shows in PowerShell as administrator, for example:
   `& "C:\Program Files\Cloudform\cloudform.exe" grant "D:\Media"` (add `--write` for the
   writable one).
4. Settings → Network: choose **My reverse proxy**, add the proxy's address under Trusted proxies and
   set the public address (for example `https://photos.example.com`). In the proxy, allow 8 MB request
   bodies and long timeouts (zip downloads of big albums take a while).
5. Settings → Backups: point the nightly state snapshots at a folder your own backup (Veeam,
   Backblaze, …) already covers. Leave the cache folder out of backups; it rebuilds itself.

## Albums from Immich

Immich keeps albums in its database, but the photos in them are the files CloudForm already reads,
so only the albums come over:

1. In Immich: Account Settings → API Keys → New API Key, with the album.read and asset.read
   permissions.
2. In CloudForm: Settings → Immich albums. Enter Immich's address as you open it in a browser (for
   example `http://192.168.1.20:2283`) and the key, then **Check first**: it lists each album and how
   many of its photos it found.
3. **Import albums.** Each Immich album, including those shared with you, becomes one of your
   albums with the same name and cover. Nothing is copied or moved, Immich isn't changed, and the key
   isn't saved.

Photos are found by name, size and folders, so it doesn't matter what path Immich's container sees
the folders under; photos uploaded straight to Immich are found if the same file is in a library.
Ones it can't find are listed per album: they're in a folder that isn't a library yet, or the first
scan hasn't reached them. Add the folder or wait, then import again: that only adds what's missing,
and never makes an album twice.

## Phone backup (replaces Syncthing)

1. The first scan hashes the files already in your library. Photos that Syncthing already copied are
   matched by their content, so phones upload only what's missing.
2. Settings → Devices: each phone backs up into a writable library with a folder template. The
   default, `{year}`, fills the same year folders Syncthing does (`2026\`, `2027\`, … created as
   needed). To keep someone's photos apart (in-laws, say), Settings → Users → their account → "Their
   phones back up to": pick any folder on the PC. Outside your libraries it becomes a library of its
   own that only they and admins see; their phones, paired ones included, use it from then on.
3. On each phone: install the app from `http://<PC address>:8420/app` at home, or
   `https://<your server>/app` (allow "Install unknown apps" for the browser once), scan the pairing
   QR code from Settings → Devices → Pair a phone, pick the phone folders to back up (Camera,
   Screenshots, WhatsApp images and videos), and follow the battery checklist (OxygenOS stops
   background apps unless they're allowed to run).
4. For two weeks, compare: the app's Backup screen shows how many of the phone's photos are on the PC,
   and Syncthing should report nothing CloudForm is missing.
5. Then remove Syncthing from the phones and the PC.

## Files and share links (replaces Nextcloud, optional)

1. Share each user's `data/<user>/files` folder from the Nextcloud container over SMB, and copy it to
   an NTFS folder on the PC, keeping dates:

   ```powershell
   robocopy \\<nextcloud-host>\nextcloud-files\<user> D:\Files\<User> /E /COPY:DAT /DCOPY:DAT /R:2 /W:5
   ```

2. Add the folder as a library (Settings → Libraries). Writable lets the Files view upload, rename and
   move; read-only keeps CloudForm from ever changing it.
3. Settings → Users: give each family account the folders it should see.
4. Share links: list the Nextcloud links you still need and make them again in CloudForm (select the
   photos, folder or file → Share). Friends get new links; old Nextcloud links stop when Nextcloud does.

## Switch off

After two weeks of matching results: stop the Syncthing, Immich (and Nextcloud) containers, keep a
final copy of their data for a month, then reclaim the resources they used.

Afterwards, test a restore twice a year: copy a nightly state snapshot back (with CloudForm stopped)
and check that accounts, albums and share links are all there.
