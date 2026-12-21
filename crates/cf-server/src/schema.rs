//! Database schemas. Append new migrations; never edit a shipped one.

/// State database: small, precious, snapshotted nightly.
pub const STATE: &[&str] = &[
    r#"
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  display_name TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  is_admin INTEGER NOT NULL DEFAULT 0,
  totp_secret TEXT,
  totp_enabled INTEGER NOT NULL DEFAULT 0,
  disabled INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE recovery_codes (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  code_hash TEXT NOT NULL,
  used_at INTEGER
);

CREATE TABLE passkeys (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  credential_id TEXT NOT NULL UNIQUE,
  public_key BLOB NOT NULL,
  alg INTEGER NOT NULL,
  sign_count INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  last_used_at INTEGER
);

CREATE TABLE sessions (
  id TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  ip TEXT NOT NULL,
  user_agent TEXT NOT NULL
);

CREATE TABLE libraries (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  writable INTEGER NOT NULL,
  marker_id TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE library_grants (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
  PRIMARY KEY (user_id, library_id)
);

CREATE TABLE devices (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  platform TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  app_version TEXT NOT NULL DEFAULT '',
  app_version_code INTEGER NOT NULL DEFAULT 0,
  dest_library_id INTEGER REFERENCES libraries(id) ON DELETE SET NULL,
  dest_template TEXT NOT NULL DEFAULT '{year}',
  created_at INTEGER NOT NULL,
  last_seen_at INTEGER,
  last_backup_at INTEGER,
  revoked_at INTEGER
);

CREATE TABLE pairing_codes (
  code_hash TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  used_at INTEGER
);

-- Every file a phone ever sent. Explorer moves/deletes never cause a re-upload.
CREATE TABLE ledger (
  device_id INTEGER NOT NULL,
  hash TEXT NOT NULL,
  size INTEGER NOT NULL,
  library_id INTEGER NOT NULL,
  rel_path TEXT NOT NULL,
  local_id TEXT,
  received_at INTEGER NOT NULL,
  PRIMARY KEY (device_id, hash)
);
CREATE INDEX ledger_hash ON ledger(hash);
CREATE INDEX ledger_path ON ledger(library_id, rel_path);

CREATE TABLE uploads (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,                 -- 'backup' | 'file'
  device_id INTEGER,
  user_id INTEGER NOT NULL,
  library_id INTEGER NOT NULL,
  hash TEXT,
  size INTEGER NOT NULL,
  name TEXT NOT NULL,
  dir TEXT,                           -- file uploads: target folder
  taken_at INTEGER,
  modified_at INTEGER,
  mime TEXT,
  local_id TEXT,
  source_dir TEXT,
  tmp_name TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  committed_at INTEGER,
  result_path TEXT,
  result_status TEXT
);
CREATE INDEX uploads_device_hash ON uploads(device_id, hash);

CREATE TABLE albums (
  id INTEGER PRIMARY KEY,
  owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  cover_uid TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE album_items (
  album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
  uid TEXT NOT NULL,
  added_at INTEGER NOT NULL,
  PRIMARY KEY (album_id, uid)
);
CREATE INDEX album_items_uid ON album_items(uid);

CREATE TABLE favorites (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  uid TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (user_id, uid)
);
CREATE INDEX favorites_uid ON favorites(uid);

CREATE TABLE shares (
  id INTEGER PRIMARY KEY,
  token TEXT NOT NULL UNIQUE,
  owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  target TEXT NOT NULL,               -- ShareTarget JSON
  title TEXT NOT NULL,
  password_hash TEXT,
  expires_at INTEGER,
  allow_download INTEGER NOT NULL DEFAULT 1,
  show_location INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  revoked_at INTEGER,
  views INTEGER NOT NULL DEFAULT 0,
  downloads INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE share_items (
  share_id INTEGER NOT NULL REFERENCES shares(id) ON DELETE CASCADE,
  uid TEXT NOT NULL,
  PRIMARY KEY (share_id, uid)
);

CREATE TABLE trash (
  id INTEGER PRIMARY KEY,
  library_id INTEGER NOT NULL,
  original_path TEXT NOT NULL,
  trash_path TEXT NOT NULL,
  is_dir INTEGER NOT NULL,
  size INTEGER NOT NULL,
  deleted_at INTEGER NOT NULL,
  deleted_by INTEGER
);

CREATE TABLE alerts (
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL,
  user_id INTEGER,                    -- NULL: server alert for admins
  level TEXT NOT NULL,
  title TEXT NOT NULL,
  detail TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  resolved_at INTEGER,
  dismissed_at INTEGER
);
CREATE INDEX alerts_key ON alerts(key, resolved_at);

CREATE TABLE audit (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  user_id INTEGER,
  ip TEXT NOT NULL,
  action TEXT NOT NULL,
  detail TEXT NOT NULL
);
"#,
    r#"
-- How each library tells files apart, decided once: 'file' (file ids survive renames: normal
-- NTFS/ReFS drives) or 'path' (drive pools and others). Never switches back to 'file'.
ALTER TABLE libraries ADD COLUMN id_mode TEXT;

-- Photos whose id isn't derived from their current path (renamed or moved while tracked by
-- path), so a rebuilt cache gives them the same id and they stay in albums, hearts and links.
CREATE TABLE path_ids (
  library_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  uid TEXT NOT NULL,
  PRIMARY KEY (library_id, path)
);
CREATE INDEX path_ids_uid ON path_ids(uid);
"#,
    r#"
-- Who uploaded a file from a browser (phone backups are known from the ledger): each account may
-- delete what it added; admins may delete anything.
CREATE TABLE file_owners (
  library_id INTEGER NOT NULL,
  rel_path TEXT NOT NULL,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (library_id, rel_path)
);

-- 1 when this device's upload put the file there; 0 when the server already had it (the phone
-- only matched it). Only a file a phone added counts as that account's own.
ALTER TABLE ledger ADD COLUMN added INTEGER NOT NULL DEFAULT 0;
UPDATE ledger SET added = 1 WHERE EXISTS (
  SELECT 1 FROM uploads u WHERE u.kind = 'backup' AND u.device_id = ledger.device_id
    AND u.hash = ledger.hash AND u.result_status = 'committed');
"#,
    r#"
-- Where an account's phones back up, chosen by an admin (NULL: the server's default library and
-- folder template). Newly paired phones start here.
ALTER TABLE users ADD COLUMN backup_library_id INTEGER REFERENCES libraries(id) ON DELETE SET NULL;
ALTER TABLE users ADD COLUMN backup_template TEXT;
"#,
    r#"
-- Folders shown in Albums as they are ("Show in Albums"), wherever they are; their subfolders show
-- as sub-albums. Nothing on disk changes, and removing one only takes it out of Albums.
CREATE TABLE linked_folders (
  library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
  dir TEXT NOT NULL,
  added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (library_id, dir)
);
"#,
    r#"
-- Groups ("Us", "In-laws"): a library in a group is seen only by that group's members, admins
-- included; a library in no group by admins and the accounts it's ticked for. Members' phones back
-- up into the group's folder unless their account has a folder of its own.
CREATE TABLE user_groups (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  backup_library_id INTEGER REFERENCES libraries(id) ON DELETE SET NULL,
  backup_template TEXT,
  created_at INTEGER NOT NULL
);
CREATE TABLE group_members (
  group_id INTEGER NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (group_id, user_id)
);
CREATE TABLE group_libraries (
  group_id INTEGER NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
  library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
  PRIMARY KEY (group_id, library_id)
);
CREATE INDEX group_libraries_library ON group_libraries(library_id);
"#,
    r#"
-- Private groups: their files are encrypted on disk with the group's key (crypto.rs).
-- 0 plain, 1 private, 2 turning plain again (its files are being decrypted).
ALTER TABLE user_groups ADD COLUMN private INTEGER NOT NULL DEFAULT 0;

-- The group key, wrapped once per way in: a member's password, browser session or phone, and the
-- admin's recovery code. With none of them left, its files can't be opened again.
CREATE TABLE group_keys (
  id INTEGER PRIMARY KEY,
  group_id INTEGER NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
  session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  device_id INTEGER REFERENCES devices(id) ON DELETE CASCADE,
  salt BLOB NOT NULL,
  wrapped BLOB NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX group_keys_group ON group_keys(group_id, kind);
"#,
    r#"
-- Music sync for Trueform phones (music.rs). A music library is never scanned for photos, never a
-- backup destination and never in a group: admins and the accounts ticked for it sync it.
ALTER TABLE libraries ADD COLUMN kind TEXT NOT NULL DEFAULT 'photos';

-- The app a device paired: 'cloudform' (photo backup) or 'trueform' (music sync only).
ALTER TABLE devices ADD COLUMN app TEXT NOT NULL DEFAULT 'cloudform';
-- A Trueform phone's last summary (MusicStatus JSON).
ALTER TABLE devices ADD COLUMN music_status TEXT;
ALTER TABLE pairing_codes ADD COLUMN app TEXT NOT NULL DEFAULT 'cloudform';

-- Files a Trueform phone is sending to a music library ("Send to PC"), resumable.
CREATE TABLE music_uploads (
  id TEXT PRIMARY KEY,
  device_id INTEGER NOT NULL,
  user_id INTEGER NOT NULL,
  library_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  size INTEGER NOT NULL,
  sha256 TEXT NOT NULL,
  replaces TEXT,
  created_at INTEGER NOT NULL
);
"#,
    r#"
-- One-time links for an account's first sign-in from anywhere, to set up its authenticator app
-- (setup_link.rs). Stored hashed; a day long; used once.
CREATE TABLE setup_links (
  token_hash TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL,
  created_by INTEGER,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  used_at INTEGER
);
CREATE INDEX setup_links_user ON setup_links(user_id);
"#,
    r#"
-- Upload links (a share whose target is a folder to drop files into, shares.rs): a note for
-- senders, an optional limit, a folder per sender, and what has come in.
ALTER TABLE shares ADD COLUMN note TEXT;
ALTER TABLE shares ADD COLUMN max_bytes INTEGER;
ALTER TABLE shares ADD COLUMN per_person INTEGER NOT NULL DEFAULT 0;
ALTER TABLE shares ADD COLUMN received_files INTEGER NOT NULL DEFAULT 0;
ALTER TABLE shares ADD COLUMN received_bytes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE shares ADD COLUMN last_received_at INTEGER;
-- An upload arriving through a link (kind 'drop'); user_id is the link's owner, sender the name
-- the sender gave.
ALTER TABLE uploads ADD COLUMN share_id INTEGER;
ALTER TABLE uploads ADD COLUMN sender TEXT;
CREATE TABLE share_uploads (
  id INTEGER PRIMARY KEY,
  share_id INTEGER NOT NULL REFERENCES shares(id) ON DELETE CASCADE,
  sender TEXT NOT NULL,
  ip TEXT NOT NULL,
  rel_path TEXT NOT NULL,
  size INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX share_uploads_share ON share_uploads(share_id, created_at);
"#,
    r#"
-- Cast keys (cast.rs): what a TV reads a phone's photos and videos with, in their URLs. Only a hash
-- is kept; a key ends when it expires, when its phone stops casting, or with its phone.
CREATE TABLE cast_keys (
  key_hash TEXT PRIMARY KEY,
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX cast_keys_device ON cast_keys(device_id);
"#,
    r#"
-- An account that shares its albums: everyone who sees photos in one of them sees the album too
-- (only those photos). With share_albums_edit they may also rename it, pick its cover and add or
-- take out photos; deleting it stays its owner's (or an admin's). Both off until the account or
-- an admin turns them on.
ALTER TABLE users ADD COLUMN share_albums INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN share_albums_edit INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- Accounts an admin lets edit photos (turn them the right way up); admins always may.
ALTER TABLE users ADD COLUMN can_edit_photos INTEGER NOT NULL DEFAULT 0;

-- Files Cloudform changed (photos turned): each version's hash, with the hash the file had before
-- Cloudform first changed it. Backups, Free up space and the nightly self-check count every
-- version as the same photo.
CREATE TABLE edited_versions (
  hash TEXT PRIMARY KEY,
  original TEXT NOT NULL
);
CREATE INDEX edited_versions_original ON edited_versions(original);
"#,
    r#"
-- Folder links that take files too (shares.rs): people add files, never change or delete any.
ALTER TABLE shares ADD COLUMN allow_upload INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- A recorded id whose photo is gone is kept for a while, with the size and modified time the file
-- had: put back (from the Trash, or with its disk), the photo is itself again.
ALTER TABLE path_ids ADD COLUMN gone_at INTEGER;
ALTER TABLE path_ids ADD COLUMN gone_size INTEGER;
ALTER TABLE path_ids ADD COLUMN gone_mtime INTEGER;
"#,
];

/// Metadata cache: disposable. Delete the file and a rescan rebuilds it.
pub const CACHE: &[&str] = &[
    r#"
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE items (
  uid TEXT PRIMARY KEY,
  library_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  dir TEXT NOT NULL,
  name TEXT NOT NULL,
  kind INTEGER NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  taken_at INTEGER NOT NULL,
  tz INTEGER,
  month TEXT NOT NULL,
  date_source TEXT NOT NULL DEFAULT 'file',
  width INTEGER NOT NULL DEFAULT 0,
  height INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER,
  camera TEXT,
  lat REAL,
  lon REAL,
  mime TEXT NOT NULL,
  thumbhash TEXT,
  thumb_v INTEGER NOT NULL DEFAULT 0,
  work INTEGER NOT NULL DEFAULT 1,     -- 1 needs processing, 0 done, 2 failed
  error TEXT,
  origin_device INTEGER,
  seq INTEGER NOT NULL,
  scan_gen INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX items_path ON items(library_id, path);
CREATE INDEX items_taken ON items(taken_at DESC, uid);
CREATE INDEX items_month ON items(month, taken_at DESC);
CREATE INDEX items_dir ON items(library_id, dir);
CREATE INDEX items_seq ON items(seq);
CREATE INDEX items_work ON items(work, mtime DESC);

CREATE TABLE tombstones (uid TEXT PRIMARY KEY, seq INTEGER NOT NULL);
CREATE INDEX tombstones_seq ON tombstones(seq);

-- Content hashes of library files, computed on demand (backup dedup, free-up checks).
CREATE TABLE hashes (
  library_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  hash TEXT NOT NULL,
  PRIMARY KEY (library_id, path)
);
CREATE INDEX hashes_hash ON hashes(hash);

CREATE TABLE previews (
  uid TEXT NOT NULL,
  size INTEGER NOT NULL,
  bytes INTEGER NOT NULL,
  last_access INTEGER NOT NULL,
  PRIMARY KEY (uid, size)
);
CREATE INDEX previews_access ON previews(last_access);
"#,
    r#"
-- Music libraries' audio files and artwork (music.rs). `seq` > 0 once the file was published to
-- phones (its checksum known); a published file that goes away stays as a row with deleted = 1.
-- A changed file keeps its old seq with sha256 NULL until it is read again.
CREATE TABLE music (
  library_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  sha256 TEXT,
  seq INTEGER NOT NULL DEFAULT 0,
  deleted INTEGER NOT NULL DEFAULT 0,
  hash_error INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (library_id, path)
);
CREATE INDEX music_seq ON music(library_id, seq);
CREATE INDEX music_pending ON music(sha256, deleted, hash_error);
"#,
    r#"
-- A music file's change time (fsutil::Stamp: NTFS ChangeTime, ctime elsewhere), as the last walk
-- saw it. It moves even when a tag editor keeps the file's size and modified time.
ALTER TABLE music ADD COLUMN ctime INTEGER;
-- 1: a published file changed (or a Rescan asked) and is read again. From here on a changed file
-- no longer loses its checksum as said above: it keeps its checksum and seq meanwhile, so phones go
-- on listing it, and takes a new seq only if its checksum, size or modified time turn out changed.
-- Rows from before have no ctime: the next walk marks every file once, which catches edits made
-- before.
ALTER TABLE music ADD COLUMN recheck INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- The timeline's months and the Albums and Files pages count and sum over the whole library: from
-- these indexes alone, without reading every photo's row. (scan_gen isn't used any more.)
CREATE INDEX items_when ON items(library_id, month, kind, origin_device, seq);
CREATE INDEX items_folder ON items(library_id, dir, taken_at, uid, thumb_v);
DROP INDEX items_dir;
"#,
];
