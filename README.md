<p align="center">
  <img src="web/static/favicon.svg" alt="" width="96">
</p>

<h1 align="center">CloudForm</h1>

<p align="center">
  <b>Your family's photos, on your own PC.</b><br>
  Phones back up into ordinary folders on a Windows PC. Everyone browses the whole library on their
  phone or in a browser, and friends open share links without an account.
</p>

<p align="center">
  <a href="https://github.com/rockenrooster/cloudform/releases/latest"><b>Download</b></a> ·
  <a href="#get-started">Get started</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#questions">Questions</a> ·
  <a href="docs/development.md">For developers</a>
</p>

<p align="center">
  <img src="docs/images/web-photos.webp" alt="The CloudForm web app: a timeline of photos by month" width="100%">
</p>

CloudForm replaces a photo server, a sync tool and a file server with one program that runs quietly
on a Windows PC. Your photos stay plain files in your own folders, sorted into year folders, so
Explorer, your backup drive and any other program still see them as they are. No cloud account, no
subscription, and nothing leaves the house unless you share it.

> [!NOTE]
> CloudForm is young (version 0.1) and updates itself often. Installing it doesn't change the
> photo folders you point it at, but keep your usual backups.

## What it does

### 📱 Backs up every phone

<p align="center">
  <img src="docs/images/phone-photos.webp" alt="The phone app's Photos tab, grouped by day" width="30%">
  &nbsp;
  <img src="docs/images/phone-viewer.webp" alt="A photo open in the phone app" width="30%">
  &nbsp;
  <img src="docs/images/phone-album.webp" alt="An album in the phone app" width="30%">
</p>

- Pair a phone by scanning a QR code. New photos and videos then back up on their own, in the
  background, into year folders (`2026\`, `2027\`, … made as they're needed).
- Uploads pick up where they stopped, every file is checked after it arrives, and a phone never
  overwrites anything on the PC.
- When a new camera app or WhatsApp brings a folder of its own, the phone asks whether to back it up
  too.
- The phone app shows the whole family library, not just its own photos: browse, search, favourite,
  share, make albums, and cast photos and videos to a TV.
- **Free up space** removes photos from the phone once they're safely on the PC.
- See at a glance whether the phone is connected to your PC, on every tab, and turn on a thin line
  with live upload and download speeds if you like.
- The app updates itself from your PC.

### 🖼️ One gallery for the whole family

<p align="center">
  <img src="docs/images/web-viewer.webp" alt="A photo open in the web app's viewer" width="49%">
  <img src="docs/images/web-albums.webp" alt="Albums in the web app" width="49%">
</p>

- A timeline of every photo and video, across all your folders, in any browser.
- Albums you make, and **folder albums**: real subfolders such as `2026\Lake weekend`, shown as
  albums automatically.
- Favourites, search by file or folder name, full-quality video, and photos turned the right way
  up without re-encoding them.
- Coming from Immich? Its albums come over in one step; the photos stay where they are.

### 🔗 Shares with anyone

<p align="center">
  <img src="docs/images/share-link.webp" alt="A shared album as a friend sees it in their browser" width="80%">
</p>

- Share photos, albums, folders or single files as a link. Friends open it in any browser, no app
  or account needed. A shared video or song plays right in the page.
- Links can expire, need a password, or allow **Download all**. Photo locations are removed
  unless you allow them, and chat apps show a preview.
- **Request files**: send someone a link, and the files they drop on it land in a folder you
  choose, without them seeing anything else.
- A folder link can also let people **add files** to the folder they see (read and write).

### 📁 Files, not just photos

<p align="center">
  <img src="docs/images/web-files.webp" alt="The Files view of a family folder" width="80%">
</p>

- Add any folder as a Files library to browse, upload, rename, move and share documents from the
  web or the phone.
- On the phone, **Share → CloudForm** from any app sends files to a folder on the PC.

### 👨‍👩‍👧 Private when it needs to be

- **Groups** ("Us", "In-laws", "Parents"): each group's folders are seen only by its members,
  admins included, and its phones back up into its own folder.
- A group's photos can be **encrypted on the PC**, opened only for its members, with a printed
  recovery code in case everyone gets locked out.
- Every account signs in with a password plus a code from an authenticator app, or a passkey.

### 🛟 Careful with your files

- Deleted files wait in a Trash folder on their own drive for 30 days.
- Every delete asks first, shows exactly what it affects, and offers Undo right after.
- Each account deletes only what it added (admins anything). A phone can only delete a mistaken
  picture it backed up in the last 30 days.

### 🔧 Looks after itself

- One Windows service with its database built in, and a tray icon that shows it's running. It runs at
  the lowest CPU and disk priority, so it never slows down a game or your work.
- Updates are signed, install at a quiet hour, and roll back on their own if something's wrong.
- A **Health** page and phone alerts warn about full or failing drives, quiet phones and
  certificate problems. A nightly snapshot keeps accounts, albums and links safe.
- Optional **music sync** keeps the TrueForm music app's copy of your music folders in step with
  the PC.

## How it works

```mermaid
flowchart LR
    phones["📱 Family phones<br/>CloudForm app"] -- "new photos" --> pc
    browser["💻 Any browser<br/>web app"] --> pc
    pc["🖥️ Your Windows PC<br/>CloudForm service"] --> folders[("📁 Your folders<br/>D:\Photos\2026\…")]
    pc -- "share links" --> friends["🌍 Friends<br/>any browser"]
```

CloudForm reads your folders in place: nothing is copied into a database or a special format. If
you uninstall it, your folders are exactly where they were.

## Get started

You need a PC with 64-bit Windows 10 or 11 that's usually on, and Android phones (Android 11 or
newer). iPhones can use the web app in Safari (**Share → Add to Home Screen** gives it an icon and its
own window), but there's no iPhone backup app.

1. **Download** `Cloudform-Setup.exe` from the
   [latest release](https://github.com/rockenrooster/cloudform/releases/latest) and run it. It isn't
   code-signed yet, so Windows may say "Windows protected your PC": click **More info → Run anyway**.
2. **Finish setup in your browser.** It opens at `http://localhost:8420/` by itself. Name your
   server, pick the folders that hold your photos, and create your account with two-step sign-in.
3. **Pair each phone.** In the web app, open **Settings → Devices → Pair a phone** and scan the code
   with the phone's camera. The page it opens offers the CloudForm app; install it, then tap
   **Open CloudForm** and **Pair**. Backups start by themselves.

   <p align="center">
     <img src="docs/images/pair-phone.webp" alt="The Pair a phone dialog with its QR code" width="70%">
   </p>
4. **Add the family.** Under **Settings → Users**, make an account for each person, and under
   **Settings → Groups**, decide who sees which folders.

A tray icon starts with Windows: click it to open CloudForm, or right-click for **Pair a phone**,
**Health** and **Updates**. CloudForm in the Start menu opens it too.

### Reach it away from home

At home, phones and browsers reach the PC directly. For backups and share links that work
anywhere, give CloudForm a web address under **Settings → Network**, and pick who handles the
HTTPS certificate:

- **My reverse proxy** (default): your proxy (Nginx Proxy Manager, Caddy, Traefik…) holds the
  certificate. Add its address under Trusted proxies, and allow 8 MB request bodies and long
  timeouts in it.
- **CloudForm**: it gets and renews a free Let's Encrypt certificate itself. Forward port 443 to the
  PC; Setup already opened it in Windows Firewall.

Phones trust what Android trusts: certificates from public authorities such as Let's Encrypt, and
your own certificate authority once it's installed on the phone (search the phone's Settings for
"CA certificate").

## Questions

<details>
<summary><b>Where are my photos kept?</b></summary>

In the folders you chose, as ordinary files: each phone's photos go into year folders inside the
folder picked for it. CloudForm's own data (accounts, albums, links, thumbnails) lives in
`C:\ProgramData\Cloudform`. Point your usual backup at both.
</details>

<details>
<summary><b>Can I still use Explorer, other apps or my backup drive?</b></summary>

Yes. Rename, move or add files in Explorer as you like; CloudForm notices right away, and albums,
favourites and links follow the files.
</details>

<details>
<summary><b>CloudForm says it can't read or write a folder.</b></summary>

The service runs as the low-privilege `NT SERVICE\Cloudform` account. The web app shows the exact
command to run in PowerShell as administrator, like:

```powershell
& "C:\Program Files\Cloudform\cloudform.exe" grant "D:\Photos" --write
```

Leave out `--write` for a folder CloudForm should only read.
</details>

<details>
<summary><b>How do updates work?</b></summary>

CloudForm checks for new releases every day and installs them at a quiet hour (3 AM unless you
change it under **Settings → Updates**). If the new version isn't healthy, it goes back to the old
one by itself. Phones get their update from your PC afterwards. Running a newer Setup also updates
in place.
</details>

<details>
<summary><b>How do I uninstall it?</b></summary>

From Windows **Settings → Apps**. The service and program go; your photo folders and CloudForm's
data folder stay.
</details>

<details>
<summary><b>I use Syncthing, Immich or Nextcloud today.</b></summary>

See [Moving over](docs/migration.md): how to try CloudForm next to what you have, and move over
when you're happy.
</details>

## For developers

CloudForm is a Rust server (`crates/`), a SvelteKit web app (`web/`) and a Kotlin and Jetpack
Compose phone app (`android/`). [Developing CloudForm](docs/development.md) covers the layout,
building, tests, releases and signing keys. [Architecture](docs/architecture.md) explains the data
layout, backup rules and update design, and [API](docs/api.md) lists every route.

## License

All rights reserved. No license is granted to use, copy or distribute this code.
