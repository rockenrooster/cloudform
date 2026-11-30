# Moving to Cloudform

Cloudform replaces Syncthing (phone backup), Immich (gallery) and Nextcloud (files and share links).
Switch one at a time, and keep each old app running for two weeks beside Cloudform before turning it
off. Never point an early build at the only copy of anything.

| Step | Replaces | When |
| --- | --- | --- |
| 1. Install Cloudform | — | First |
| 2. Phone backup | Syncthing | Once backups run |
| 3. Files and share links | Nextcloud | After step 2 |
| 4. Gallery and albums | Immich | After step 2 |
| 5. Switch off the old apps | All three | Two weeks after each step |

## 1. Install Cloudform

1. Download `Cloudform-Setup.exe` from the latest release and run it. It installs the service (it
   starts with Windows), opens the firewall for phones, adds the tray icon, and opens the setup page.
2. In the setup page: name the server, add your photo folders as libraries (for example `D:\Media`;
   mark the one phones back up into as writable), create your account and set up the authenticator
   app (every account uses one).
3. The service runs as `NT SERVICE\Cloudform`. If the setup page says it can't read or write a
   folder, run the command it shows in an administrator terminal, for example:
   `cloudform grant "D:\Media" --write`.
4. Settings → Network: choose **My reverse proxy**, add the proxy's address under Trusted proxies and
   set the public address (for example `https://photos.example.com`). In the proxy, allow 8 MB request
   bodies and long timeouts (zip downloads of big albums take a while).
5. Settings → Backups: point the nightly state snapshots at a folder your own backup
   already covers. Leave the cache folder out of backups; it rebuilds itself.

## 2. Phone backup (replaces Syncthing)

1. The first scan hashes the files already in your library. Photos that Syncthing already copied are
   matched by their content, so phones upload only what's missing.
2. Settings → Devices: each phone backs up into a library with a folder template. The default,
   `{year}`, fills the same year folders Syncthing does (`2026\`, `2027\`, … created as needed).
3. On each phone: install the app from `https://<your server>/app` (allow "Install unknown apps" for
   the browser once), scan the pairing QR code from Settings → Devices → Pair a phone, pick the phone
   folders to back up (Camera, Screenshots, WhatsApp images and videos), and follow the battery
   checklist (OxygenOS stops background apps unless they're allowed to run).
4. For two weeks, compare: the app's Backup screen shows how many of the phone's photos are on the PC,
   and Syncthing should report nothing Cloudform is missing.
5. Then remove Syncthing from the phones and the PC.

## 3. Files and share links (replaces Nextcloud)

1. Share each user's `data/<user>/files` folder from the Nextcloud container over SMB, and copy it to
   an NTFS folder on the PC, keeping dates:

   ```powershell
   robocopy \\<nextcloud-host>\nextcloud-files\<user> D:\Files\<User> /E /COPY:DAT /DCOPY:DAT /R:2 /W:5
   ```

2. Add the folder as a library (Settings → Libraries). Writable lets the Files view upload, rename and
   move; read-only keeps Cloudform from ever changing it.
3. Settings → Users: give each family account the folders it should see.
4. Share links: list the Nextcloud links you still need and make them again in Cloudform (select the
   photos, folder or file → Share). Friends get new links; old Nextcloud links stop when Nextcloud does.

## 4. Gallery and albums (replaces Immich)

1. Immich reads the same folders, so there is nothing to copy: the Cloudform timeline and Folders view
   show everything once the first scan and thumbnails finish (the Health page shows progress).
2. Albums, faces and favorites live in Immich's database and don't carry over. Recreate the albums you
   want (Albums → New album; turn on "Move into a folder" to make it a real subfolder) and heart your
   favorites again.

## 5. Switch off

After two weeks of matching results for each step: stop the Syncthing, Nextcloud and Immich
containers, keep a final copy of their data for a month, then reclaim the resources they used.

Afterwards, test a restore twice a year: copy a nightly state snapshot back (with Cloudform stopped)
and check that accounts, albums and share links are all there.
