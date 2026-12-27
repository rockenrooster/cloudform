//! Server-rendered pages: share links (with Open Graph tags for chat previews), the app download
//! page, and the page a pairing link opens on a phone.

use std::sync::OnceLock;

use cf_proto::{AppRelease, ItemSummary, MediaKind};
use minijinja::{Environment, context};

pub const SHARE_CSS: &str = include_str!("../assets/share.css");
pub const SHARE_JS: &str = include_str!("../assets/share.js");
pub const TOKENS_CSS: &str = include_str!("../assets/tokens.css");
pub const DROP_JS: &str = include_str!("../assets/drop.js");

const BASE: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="robots" content="noindex, nofollow">
<meta name="referrer" content="no-referrer">
<meta name="theme-color" content="#0C0E12">
<title>{{ title }}</title>
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
{% block head %}{% endblock %}
<link rel="stylesheet" href="/_cf/tokens.css?v={{ v }}">
<link rel="stylesheet" href="/_cf/share.css?v={{ v }}">
</head>
<body>
{% block body %}{% endblock %}
</body>
</html>"##;

const SHARE: &str = r##"{% extends "base" %}
{% block head %}
{% if og %}<meta property="og:type" content="website">
<meta property="og:title" content="{{ title }}">
<meta property="og:description" content="{{ summary }}">
<meta property="og:url" content="{{ url }}">
{% if og_image %}<meta property="og:image" content="{{ og_image }}">
<meta name="twitter:card" content="summary_large_image">{% endif %}{% endif %}
{% endblock %}
{% block body %}
<header class="top">
  <div>
    <h1>{{ title }}</h1>
    <div class="meta">{{ summary }} · shared from {{ server }}</div>
  </div>
  {% if allow_download and count > 0 %}
  <a class="btn btn-primary" href="/s/{{ token }}/zip" download>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12m0 0-4-4m4 4 4-4M5 21h14"/></svg>
    Download all{% if size %} ({{ size }}){% endif %}
  </a>
  {% endif %}
</header>
{% if zone %}<details class="add-files">
  <summary class="btn btn-ghost"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 15V3m0 0L8 7m4-4 4 4M5 21h14"/></svg> Add files</summary>
  <div class="drop">{% if add_secure %}{% include "dropzone" %}{% else %}<p class="drop-note">This page came over plain HTTP, so files sent from it wouldn't be private. Open the link starting with https:// to add files.</p>{% endif %}</div>
</details>{% endif %}
{% if count == 0 %}<p class="empty">Nothing here yet.</p>{% endif %}
{% if locked %}<p class="empty">Some of these photos can't be shown right now. Try again in a little while.</p>{% endif %}
<main id="grid" class="grid" aria-label="Photos and videos"></main>
<div id="viewer" class="viewer" role="dialog" aria-modal="true" aria-label="Viewer">
  <div class="bar">
    <span class="count"></span>
    {% if allow_download %}<a class="icon" data-act="download" href="#" aria-label="Download original" download>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m0 0-4-4m4 4 4-4M5 21h14"/></svg></a>{% endif %}
    <button class="icon" data-act="close" aria-label="Close">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
  </div>
  <button class="icon nav prev" aria-label="Previous"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m15 18-6-6 6-6"/></svg></button>
  <button class="icon nav next" aria-label="Next"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m9 18 6-6-6-6"/></svg></button>
  <div class="stage"></div>
</div>
<p class="foot">Shared privately with CloudForm. Only people with this link can see it.</p>
<script id="items" type="application/json">{{ items_json }}</script>
<script src="/_cf/share.js?v={{ v }}" defer></script>
{% endblock %}"##;

/// A gallery link's only photo or video, large (its preview tags are the gallery's). The size keeps
/// its place on the page until it's there.
const ONE: &str = r##"{% extends "share" %}
{% block body %}
<header class="top">
  <div>
    <h1>{{ title }}</h1>
    <div class="meta">{{ summary }} · shared from {{ server }}</div>
  </div>
  {% if allow_download %}
  <a class="btn btn-primary" href="/s/{{ token }}/o/{{ one.uid }}?download=1&v={{ one.v }}" download>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12m0 0-4-4m4 4 4-4M5 21h14"/></svg>
    Download{% if size %} ({{ size }}){% endif %}
  </a>
  {% endif %}
</header>
{% if locked %}<p class="empty">This {{ "video" if one.video else "photo" }} can't be shown right now. Try again in a little while.</p>{% endif %}
<main class="one">
  {% if one.video %}<video src="/s/{{ token }}/o/{{ one.uid }}?v={{ one.v }}" poster="/s/{{ token }}/p/{{ one.uid }}?size=1080&v={{ one.v }}"{% if one.w %} width="{{ one.w }}" height="{{ one.h }}"{% endif %} controls playsinline preload="metadata"></video>
  {% else %}<a href="/s/{{ token }}/p/{{ one.uid }}?size=4096&v={{ one.v }}" title="Open it full size"><img src="/s/{{ token }}/p/{{ one.uid }}?size=1600&v={{ one.v }}" alt="{{ title }}"{% if one.w %} width="{{ one.w }}" height="{{ one.h }}"{% endif %}></a>{% endif %}
</main>
<p class="foot">Shared privately with CloudForm. Only people with this link can see it.</p>
{% if one.video %}<script src="/_cf/share.js?v={{ v }}" defer></script>{% endif %}
{% endblock %}"##;

const FILE: &str = r##"{% extends "base" %}
{% block body %}
{% if kind %}
<header class="top">
  <div>
    <h1>{{ title }}</h1>
    <div class="meta">{{ name }}{% if size %} · {{ size }}{% endif %} · shared from {{ server }}</div>
  </div>
  {% if allow_download %}
  <a class="btn btn-primary" href="/s/{{ token }}/file" download>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12m0 0-4-4m4 4 4-4M5 21h14"/></svg>
    Download
  </a>
  {% endif %}
</header>
<main class="one">
  {% if kind == "video" %}<video src="/s/{{ token }}/file?play=1" poster="/s/{{ token }}/ft?size=1080" controls playsinline preload="metadata"></video>
  {% elif kind == "audio" %}<audio src="/s/{{ token }}/file?play=1" controls preload="metadata"></audio>
  {% else %}<img src="/s/{{ token }}/ft?size=1600" alt="{{ name }}">{% endif %}
</main>
<p class="foot">Shared privately with CloudForm. Only people with this link can see it.</p>
{% else %}
<div class="center"><div class="card">
  <h1>{{ title }}</h1>
  <p>{{ name }}{% if size %} · {{ size }}{% endif %}<br>Shared from {{ server }}</p>
  {% if allow_download %}<a class="btn btn-primary" href="/s/{{ token }}/file" download>Download</a>
  {% else %}<p>Downloads are turned off for this link.</p>{% endif %}
</div></div>
{% endif %}
{% endblock %}"##;

const FOLDER: &str = r##"{% extends "base" %}
{% block body %}
<header class="top">
  <div>
    <h1>{{ heading }}</h1>
    {% if crumbs %}<nav class="crumbs" aria-label="Folder path">{% for c in crumbs %}<a href="{{ c.href }}">{{ c.name }}</a><span aria-hidden="true"> › </span>{% endfor %}<span>{{ heading }}</span></nav>{% endif %}
    <div class="meta">{{ summary }} · shared from {{ server }}</div>
  </div>
  {% if allow_download and files > 0 %}
  <a class="btn btn-primary" href="{{ zip }}" download>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12m0 0-4-4m4 4 4-4M5 21h14"/></svg>
    Download all
  </a>
  {% endif %}
</header>
{% if zone %}<details class="add-files">
  <summary class="btn btn-ghost"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 15V3m0 0L8 7m4-4 4 4M5 21h14"/></svg> Add files</summary>
  <div class="drop">{% if add_secure %}{% include "dropzone" %}{% else %}<p class="drop-note">This page came over plain HTTP, so files sent from it wouldn't be private. Open the link starting with https:// to add files.</p>{% endif %}</div>
</details>{% endif %}
{% if not entries %}<p class="empty">This folder is empty.</p>{% endif %}
<ul class="files" aria-label="Files">
{% for e in entries %}
  <li><a class="file{% if not e.href %} plain{% endif %}"{% if e.href %} href="{{ e.href }}"{% endif %}{% if e.open %} target="_blank" rel="noopener"{% endif %}>
    <span class="ic" aria-hidden="true">{% if e.thumb %}<img src="{{ e.thumb }}" alt="" loading="lazy">{% elif e.dir %}<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>{% else %}<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/></svg>{% endif %}</span>
    <span class="nm">{{ e.name }}</span>
    <span class="sz">{{ e.size }}</span>
  </a></li>
{% endfor %}
</ul>
<p class="foot">Shared privately with CloudForm. Only people with this link can see it.</p>
{% endblock %}"##;

const DROP: &str = r##"{% extends "base" %}
{% block body %}
<header class="top narrow">
  <div>
    <h1>{{ title }}</h1>
    <div class="meta">Send files to {{ server }}{% if left %} · room for {{ left }}{% endif %}</div>
  </div>
</header>
<main class="drop">
  {% if note %}<p class="drop-note">{{ note }}</p>{% endif %}
  {% include "dropzone" %}
</main>
<p class="foot">Sent privately with CloudForm. Only whoever made this link sees the files.</p>
{% endblock %}"##;

/// A sender's name, a drop zone and their files as they go (drop.js): upload links' pages, and
/// folder links that let people add files. `zone` holds the script's settings and the hint.
const DROPZONE: &str = r##"<label class="drop-name">
    <span>Your name</span>
    <input id="sender" class="field" maxlength="60" autocomplete="name" placeholder="So they know who sent these">
  </label>
  <div id="zone" class="zone" role="button" tabindex="0" aria-describedby="zone-hint">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 15V3m0 0L8 7m4-4 4 4M5 21h14"/></svg>
    <strong>Drop files here or choose them</strong>
    <span id="zone-hint" class="meta">{{ zone.hint }}</span>
    <input id="pick" type="file" multiple hidden>
  </div>
  <p id="error" class="error" role="alert" hidden></p>
  <ul id="sent" class="files" aria-label="Your files" aria-live="polite"></ul>
  <script id="cfg" type="application/json">{{ zone.cfg_json }}</script>
  <script src="/_cf/drop.js?v={{ v }}" defer></script>"##;

const PASSWORD: &str = r##"{% extends "base" %}
{% block body %}
<div class="center"><form class="card" method="post" action="/s/{{ token }}/unlock">
  <h1>{{ title }}</h1>
  <p>This link is protected. Enter the password you were given.</p>
  {% if wrong %}<p class="error" role="alert">That password isn't right. Try again.</p>{% endif %}
  <label for="pw" class="meta">Password</label>
  <input id="pw" class="field" type="password" name="password" autocomplete="current-password" autofocus required>
  <button class="btn btn-primary" type="submit">Open</button>
</form></div>
{% endblock %}"##;

const MESSAGE: &str = r##"{% extends "base" %}
{% block body %}
<div class="center"><div class="card"><h1>{{ title }}</h1><p>{{ text }}</p></div></div>
{% endblock %}"##;

const APP: &str = r##"{% extends "base" %}
{% block body %}
<div class="center"><div class="card">
  <h1>Get the CloudForm app</h1>
  {% if rel %}
  <p>CloudForm {{ rel.version_name }} for Android · {{ size }}</p>
  <a class="btn btn-primary" href="/app/cloudform-{{ rel.version_name }}.apk">Download the app</a>
  <ol class="steps">
    <li>Open the downloaded file. If Android asks, allow installs from your browser.</li>
    <li>Open CloudForm and scan the pairing code shown in the web app (Settings → Devices).</li>
    <li>After that the app updates itself.</li>
  </ol>
  {% else %}
  <p>This server doesn't carry the phone app yet. It arrives with the next server update.</p>
  {% endif %}
</div></div>
{% endblock %}"##;

const PAIR: &str = r##"{% extends "base" %}
{% block body %}
<div class="center"><div class="card pair">
  <h1>Pair this phone</h1>
  <p>Back up this phone to {{ server }}, and browse your photos and files on it.</p>
  {% if not android %}<p class="pair-note">Open this link on the Android phone you're pairing.</p>{% endif %}
  {% if missing %}<p class="pair-note" role="alert">CloudForm isn't on this phone yet. Download it below, install it, then tap Open CloudForm again.</p>{% endif %}
  <a class="btn btn-primary pair-open" href="{{ intent }}">Open CloudForm</a>
  <p class="meta">The app shows where it pairs; tap Pair there. The code works once, for 5 minutes from when it was made.</p>

  <h2>No app yet?</h2>
  {% if rel %}
  <a class="btn btn-ghost" href="/app/cloudform-{{ rel.version_name }}.apk">Download CloudForm · {{ size }}</a>
  <ol class="steps">
    <li>Open the downloaded file. If Android asks, allow installs from your browser.</li>
    <li>Come back to this page and tap Open CloudForm.</li>
  </ol>
  {% else %}
  <p>This server doesn't carry the phone app yet. It arrives with the next server update.</p>
  {% endif %}

  <h2>Button didn't open the app?</h2>
  <p>In CloudForm, tap Enter a pairing code and type these in:</p>
  <dl class="pair-code">
    <dt>Address</dt><dd>{{ address }}</dd>
    <dt>Code</dt><dd>{{ code }}</dd>
  </dl>
</div></div>
{% endblock %}"##;

/// The page a pairing link (`<server>/pair/<code>`) opens.
pub struct PairPage<'a> {
    pub server: &'a str,
    /// The address this page was opened at; the app pairs there.
    pub server_url: &'a str,
    pub code: &'a str,
    pub rel: Option<&'a AppRelease>,
    /// The app wasn't installed when "Open CloudForm" was tapped (Chrome's fallback).
    pub missing: bool,
    pub android: bool,
}

/// The app package the page's button opens.
const APP_PACKAGE: &str = "io.github.rockenrooster.cloudform";

pub fn pair_page(p: &PairPage) -> String {
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    // Chrome (and Firefox, Samsung Internet) open an installed app from an intent:// link; without
    // the app they go to the fallback: this page again, saying so.
    let fallback = format!("{}/pair/{}?missing=1", p.server_url, p.code);
    let intent = format!(
        "intent://pair?server={}&code={}#Intent;scheme=cloudform;package={APP_PACKAGE};S.browser_fallback_url={};end",
        enc(p.server_url),
        enc(p.code),
        enc(&fallback),
    );
    let address = p
        .server_url
        .split_once("://")
        .map_or(p.server_url, |(_, rest)| rest);
    render(
        "pair",
        context! {
            title => "Pair this phone · CloudForm", server => p.server, code => p.code, intent, address,
            missing => p.missing, android => p.android,
            rel => p.rel.map(|r| context! { version_name => r.version_name.clone() }),
            size => p.rel.map(|r| human_size(r.size)),
        },
    )
}

fn env() -> &'static Environment<'static> {
    static ENV: OnceLock<Environment<'static>> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut e = Environment::new();
        // Names end in .html so autoescaping applies.
        e.set_auto_escape_callback(|_| minijinja::AutoEscape::Html);
        // The pages' own CSS and scripts, by content: an update's changes reach every browser at
        // once instead of after their cached copies expire.
        let v = blake3::hash(
            [SHARE_CSS, SHARE_JS, TOKENS_CSS, DROP_JS]
                .concat()
                .as_bytes(),
        )
        .to_hex();
        e.add_global("v", v[..10].to_string());
        for (n, t) in [
            ("base", BASE),
            ("share", SHARE),
            ("one", ONE),
            ("file", FILE),
            ("folder", FOLDER),
            ("drop", DROP),
            ("dropzone", DROPZONE),
            ("password", PASSWORD),
            ("message", MESSAGE),
            ("app", APP),
            ("pair", PAIR),
        ] {
            e.add_template(n, t).expect("template");
        }
        e
    })
}

fn render(name: &str, ctx: minijinja::Value) -> String {
    env()
        .get_template(name)
        .and_then(|t| t.render(ctx))
        .unwrap_or_else(|e| {
            tracing::error!("template {name}: {e}");
            "<!doctype html><title>Error</title><p>Something went wrong.</p>".into()
        })
}

/// A file's size for people: bytes and KB for small ones, then MB, GB and TB.
pub fn human_size(b: u64) -> String {
    match b {
        0..1_000 => format!("{b} bytes"),
        1_000..1_000_000 => format!("{} KB", b / 1_000),
        _ => crate::library::human_bytes(b),
    }
}

pub struct SharePage<'a> {
    pub title: &'a str,
    pub token: &'a str,
    pub url: &'a str,
    pub items: &'a [ItemSummary],
    /// Some of them are in an encrypted group that's locked right now.
    pub locked: bool,
    pub allow_download: bool,
    pub og_image: Option<&'a str>,
    pub og: bool,
    pub server: &'a str,
    /// The link lets people add files to its folder.
    pub add: Option<AddFiles<'a>>,
}

/// A folder link's "Add files" panel.
pub struct AddFiles<'a> {
    pub token: &'a str,
    /// The folder the page shows, relative to the shared one: files go there.
    pub p: &'a str,
    /// False when the page came over plain HTTP from outside: files sent from it wouldn't be
    /// private, so the panel says to open the https:// link instead.
    pub secure: bool,
}

/// What the drop zone needs: drop.js's settings (`<` escaped so they can't close the script tag)
/// and the hint under it.
fn zone(cfg: serde_json::Value, hint: &str) -> minijinja::Value {
    let json = cfg
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    context! { cfg_json => minijinja::Value::from_safe_string(json), hint }
}

fn add_zone(a: Option<&AddFiles<'_>>) -> Option<minijinja::Value> {
    a.map(|a| {
        zone(
            serde_json::json!({ "token": a.token, "p": a.p, "reload": true }),
            "They're added to this folder. Nothing already here can be changed or deleted.",
        )
    })
}

/// JSON for the page script; `<` is escaped so it can't close the script tag.
fn items_json(p: &SharePage<'_>) -> String {
    let items: Vec<serde_json::Value> = p
        .items
        .iter()
        .map(|i| {
            serde_json::json!({
                "uid": i.uid, "kind": if i.kind == MediaKind::Video { "video" } else { "image" },
                "w": i.width, "h": i.height, "thumbhash": i.thumbhash, "thumb_v": i.thumb_v, "duration_ms": i.duration_ms,
            })
        })
        .collect();
    serde_json::json!({ "token": p.token, "allow_download": p.allow_download, "items": items })
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

/// How many photos and videos: "3 photos and 1 video", "1 photo", or "Empty".
pub fn counted(kinds: impl Iterator<Item = MediaKind>) -> String {
    let (videos, photos): (Vec<_>, Vec<_>) = kinds.partition(|k| *k == MediaKind::Video);
    let mut parts = vec![];
    for (n, what) in [(photos.len(), "photo"), (videos.len(), "video")] {
        if n > 0 {
            parts.push(format!("{n} {what}{}", if n == 1 { "" } else { "s" }));
        }
    }
    if parts.is_empty() {
        "Empty".to_string()
    } else {
        parts.join(" and ")
    }
}

pub fn share_page(p: &SharePage<'_>) -> String {
    let summary = counted(p.items.iter().map(|i| i.kind));
    let total: u64 = p.items.iter().map(|i| i.size).sum();
    // One photo or video shows large, not as a grid of one, unless people can add more to it. (A
    // locked one shows a padlock, which isn't its size.)
    let one = match (p.items, &p.add) {
        ([i], None) => {
            let sized = i.width > 0 && i.height > 0 && !p.locked;
            Some(context! {
                uid => i.uid, v => i.thumb_v, video => i.kind == MediaKind::Video,
                w => sized.then_some(i.width), h => i.height,
            })
        }
        _ => None,
    };
    render(
        if one.is_some() { "one" } else { "share" },
        context! {
            one,
            title => p.title, token => p.token, url => p.url, og => p.og, og_image => p.og_image,
            summary => summary, server => p.server, allow_download => p.allow_download,
            count => p.items.len(), size => (total > 0).then(|| human_size(total)), locked => p.locked,
            items_json => minijinja::Value::from_safe_string(items_json(p)),
            zone => add_zone(p.add.as_ref()), add_secure => p.add.as_ref().is_some_and(|a| a.secure),
        },
    )
}

/// A file link's page: a video or song plays and a photo shows (`kind`: `video`, `audio`,
/// `image`); anything else is a card to download it.
pub fn file_share_page(
    title: &str,
    token: &str,
    name: &str,
    size: u64,
    allow_download: bool,
    server: &str,
    kind: Option<&str>,
) -> String {
    render(
        "file",
        context! { title, token, name, size => (size > 0).then(|| human_size(size)), allow_download, server, kind },
    )
}

/// One row of a shared Files folder: a subfolder (opens it), or a file (opens or downloads it).
#[derive(serde::Serialize)]
pub struct FolderEntry {
    pub name: String,
    pub dir: bool,
    /// Size, for files.
    pub size: String,
    /// Where tapping it goes; none when downloads are off and it has no picture.
    pub href: Option<String>,
    /// Opens in a new tab (a file), not here (a folder).
    pub open: bool,
    pub thumb: Option<String>,
}

#[derive(serde::Serialize)]
pub struct Crumb {
    pub name: String,
    pub href: String,
}

pub struct FolderPage<'a> {
    pub heading: &'a str,
    pub crumbs: Vec<Crumb>,
    pub entries: Vec<FolderEntry>,
    pub allow_download: bool,
    pub zip: String,
    pub server: &'a str,
    pub add: Option<AddFiles<'a>>,
}

/// A folder shared from a Files library: its files as a list, with subfolders to open.
pub fn folder_page(p: FolderPage<'_>) -> String {
    let dirs = p.entries.iter().filter(|e| e.dir).count();
    let files = p.entries.len() - dirs;
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let summary = match (dirs, files) {
        (0, 0) => "Empty".to_string(),
        (0, f) => plural(f, "file"),
        (d, 0) => plural(d, "folder"),
        (d, f) => format!("{} and {}", plural(d, "folder"), plural(f, "file")),
    };
    render(
        "folder",
        context! {
            title => p.heading, heading => p.heading, crumbs => p.crumbs, entries => p.entries,
            summary, files, allow_download => p.allow_download, zip => p.zip, server => p.server,
            zone => add_zone(p.add.as_ref()), add_secure => p.add.as_ref().is_some_and(|a| a.secure),
        },
    )
}

pub struct DropPage<'a> {
    pub title: &'a str,
    pub token: &'a str,
    pub note: Option<&'a str>,
    /// Room left, in bytes, when the link has a limit.
    pub left: Option<u64>,
    pub per_person: bool,
    pub server: &'a str,
}

/// An upload link's page: a name, a drop zone and the sender's own files as they go.
pub fn drop_page(p: &DropPage<'_>) -> String {
    let hint = if p.per_person {
        "They go in a folder with your name. You won't see anyone else's files."
    } else {
        "They go straight to the folder this link is for. You won't see anyone else's files."
    };
    render(
        "drop",
        context! {
            title => p.title, note => p.note, server => p.server, left => p.left.map(human_size),
            zone => zone(serde_json::json!({ "token": p.token, "left": p.left }), hint),
        },
    )
}

pub fn password_page(title: &str, token: &str, wrong: bool) -> String {
    render("password", context! { title, token, wrong })
}

pub fn message_page(title: &str, text: &str) -> String {
    render("message", context! { title, text })
}

pub fn app_page(server: &str, rel: Option<&AppRelease>) -> String {
    render(
        "app",
        context! {
            title => "Get the CloudForm app", server,
            rel => rel.map(|r| context! { version_name => r.version_name.clone() }),
            size => rel.map(|r| human_size(r.size)),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_page_escapes_and_has_og() {
        let items = vec![];
        let html = share_page(&SharePage {
            title: "<b>Beach</b>",
            token: "tok",
            url: "https://x/s/tok",
            items: &items,
            locked: false,
            allow_download: true,
            og_image: Some("https://x/s/tok/p/1"),
            og: true,
            server: "Home",
            add: None,
        });
        assert!(html.contains("&lt;b&gt;Beach&lt;") && !html.contains("<b>Beach"));
        assert!(!html.contains("can't be shown right now"));
        assert!(html.contains("og:image"));
        let locked = share_page(&SharePage {
            og: false,
            og_image: None,
            ..SharePage {
                title: "t",
                token: "tok",
                url: "u",
                items: &items,
                locked: true,
                allow_download: false,
                og_image: None,
                og: false,
                server: "s",
                add: None,
            }
        });
        assert!(!locked.contains("og:title"));
        assert!(locked.contains("can't be shown right now"));
        assert!(app_page("Home", None).contains("doesn't carry"));
    }

    /// A link to one photo or video shows it large; two are still a grid.
    #[test]
    fn a_link_to_one_photo_shows_it() {
        let item = |uid: &str, kind| ItemSummary {
            uid: uid.into(),
            library_id: 1,
            path: "2024/IMG_1.jpg".into(),
            kind,
            taken_at: 0,
            tz: None,
            width: 4000,
            height: 3000,
            size: 200_000,
            duration_ms: None,
            thumbhash: None,
            thumb_v: 7,
            mime: "image/jpeg".into(),
            origin_device: None,
            favorite: false,
        };
        // As a browser reads its attributes.
        let page = |items: &[ItemSummary], allow_download, locked, add| {
            share_page(&SharePage {
                title: "Lake",
                token: "tok",
                url: "https://x/s/tok",
                items,
                locked,
                allow_download,
                og_image: Some("https://x/s/tok/p/a?size=1080"),
                og: true,
                server: "Home",
                add,
            })
            .replace("&#x2f;", "/")
        };
        let (photo, video) = (item("a", MediaKind::Image), item("b", MediaKind::Video));
        let is_grid = |html: &str| html.contains("id=\"grid\"") && html.contains("id=\"items\"");

        let html = page(std::slice::from_ref(&photo), true, false, None);
        assert!(!is_grid(&html) && !html.contains("Download all"), "{html}");
        assert!(html.contains(
            "<a href=\"/s/tok/p/a?size=4096&v=7\" title=\"Open it full size\"><img src=\"/s/tok/p/a?size=1600&v=7\" alt=\"Lake\" width=\"4000\" height=\"3000\"></a>"
        ), "{html}");
        // The original itself, not a zip of it.
        assert!(html.contains("href=\"/s/tok/o/a?download=1&v=7\" download>"));
        assert!(html.contains("Download (200 KB)") && !html.contains("/zip"));
        assert!(html.contains("property=\"og:image\" content=\"https://x/s/tok/p/a?size=1080\""));
        assert!(html.contains("1 photo · shared from Home") && html.contains("<h1>Lake</h1>"));

        let html = page(std::slice::from_ref(&video), true, false, None);
        assert!(html.contains(
            "<video src=\"/s/tok/o/b?v=7\" poster=\"/s/tok/p/b?size=1080&v=7\" width=\"4000\" height=\"3000\" controls"
        ), "{html}");
        assert!(!is_grid(&html) && html.contains("href=\"/s/tok/o/b?download=1&v=7\" download>"));

        // Downloads off: it still shows or plays, with nothing to download.
        for i in [&photo, &video] {
            let html = page(std::slice::from_ref(i), false, false, None);
            assert!(
                html.contains("class=\"one\"") && !html.contains("download"),
                "{html}"
            );
        }
        // Its group is locked: said so, beside a padlock that isn't the photo's size.
        let html = page(std::slice::from_ref(&photo), true, true, None);
        assert!(
            html.contains("This photo can't be shown right now")
                && !html.contains("width=\"4000\"")
        );

        // Two are a grid, and so is one in a folder people add to.
        let html = page(&[photo.clone(), video], true, false, None);
        assert!(is_grid(&html) && html.contains("Download all"));
        let add = AddFiles {
            token: "tok",
            p: "",
            secure: true,
        };
        let html = page(&[photo], true, false, Some(add));
        assert!(is_grid(&html) && html.contains("Add files"));
    }

    #[test]
    fn pair_page_opens_the_app_with_the_code() {
        let page = |missing, android| {
            pair_page(&PairPage {
                server: "<Home>",
                server_url: "http://192.168.1.5:8420",
                code: "ABCD-1234",
                rel: None,
                missing,
                android,
            })
        };
        let html = page(false, true);
        // The app link (as a browser reads the attribute), with its parts encoded and the
        // fallback back to this page.
        let href = html.replace("&#x2f;", "/").replace("&amp;", "&");
        assert!(href.contains(
            "href=\"intent://pair?server=http%3A%2F%2F192.168.1.5%3A8420&code=ABCD-1234#Intent;scheme=cloudform;package=io.github.rockenrooster.cloudform;S.browser_fallback_url=http%3A%2F%2F192.168.1.5%3A8420%2Fpair%2FABCD-1234%3Fmissing%3D1;end\""
        ));
        assert!(html.contains("&lt;Home&gt;") && !html.contains("<Home>"));
        assert!(html.contains("<dd>192.168.1.5:8420</dd>") && html.contains("<dd>ABCD-1234</dd>"));
        assert!(
            !html.contains("isn't on this phone yet")
                && !html.contains("Android phone you're pairing")
        );
        assert!(page(true, false).contains("isn't on this phone yet"));
        assert!(page(false, false).contains("Android phone you're pairing"));
    }
}
