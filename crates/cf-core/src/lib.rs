//! Cloudform phone engine. The same code backs the Android app (through cf-ffi) and cf-cli,
//! so the backup engine can be tested on a PC before it runs on a phone.

pub mod backup;
pub mod client;
pub mod error;
pub mod hash;
pub mod store;
pub mod tls;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use cf_proto::*;

pub use backup::{BackupListener, BackupSummary, FileOpener, Phase, Progress};
pub use client::{Client, parse_pair_url};
pub use error::{CoreError, Result};
pub use store::{FolderView, ItemVersion, ListFilter, LocalItem, MonthCount, QueueStats, Store};

/// Outcome of a password sign-in from a device.
pub enum DeviceLogin {
    Paired(PairResponse),
    MfaRequired {
        mfa_token: String,
        methods: Vec<String>,
    },
}

pub struct Core {
    pub store: Store,
    client: RwLock<Option<Client>>,
    app: RwLock<Option<(String, i64)>>,
    cancel: AtomicBool,
    running: AtomicBool,
}

impl Core {
    /// Opens (or creates) the local database in `data_dir`.
    pub fn open(data_dir: &Path) -> Result<Self> {
        Ok(Self {
            store: Store::open(&data_dir.join("cloudform-core.db"))?,
            client: RwLock::new(None),
            app: RwLock::new(None),
            cancel: AtomicBool::new(false),
            running: AtomicBool::new(false),
        })
    }

    /// Restores a session after app start. The token lives in secure storage on the phone side.
    /// The app's own version, sent with requests so the server knows which build each phone runs.
    pub fn set_app_info(&self, version: &str, code: i64) {
        *self.app.write().unwrap_or_else(|p| p.into_inner()) = Some((version.to_string(), code));
        let mut c = self.client.write().unwrap_or_else(|p| p.into_inner());
        if let Some(cl) = c.take() {
            *c = Some(cl.with_app(version, code));
        }
    }

    /// `alternates` are the server's other addresses (from pairing and heartbeats).
    pub fn set_session(&self, server_url: &str, token: &str, alternates: &[String]) -> Result<()> {
        let mut c = Client::new(server_url, Some(token.to_string()))?.with_alternates(alternates);
        if let Some((v, code)) = self.app.read().unwrap_or_else(|p| p.into_inner()).clone() {
            c = c.with_app(&v, code);
        }
        *self.client.write().unwrap_or_else(|p| p.into_inner()) = Some(c);
        Ok(())
    }

    /// The phone moved to another network: plain-HTTP addresses are checked again before use.
    pub fn network_changed(&self) {
        if let Some(c) = self
            .client
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            c.network_changed();
        }
    }

    /// The address in use, when the token may go there now (HTTPS, or checked on this network).
    pub fn verified_server_url(&self) -> Option<String> {
        self.client.read().ok()?.as_ref()?.verified_base_url()
    }

    /// Like [`Self::verified_server_url`], checking (and failing over) first when it has to.
    pub async fn ensure_verified_server_url(&self) -> Option<String> {
        self.client().ok()?.ensure_verified_base_url().await
    }

    pub fn clear_session(&self) -> Result<()> {
        *self.client.write().unwrap_or_else(|p| p.into_inner()) = None;
        self.store.reset_listing()
    }

    /// The phone is paired with server `server_id` (said at pairing and at each start). When the
    /// record of what was backed up belongs to a different server, it means nothing there: it's
    /// cleared, so the new PC is asked about every photo (it matches what it already has, and gets
    /// the rest). A phone with no record yet just notes this one. Returns whether it was cleared.
    pub fn paired_with(&self, server_id: &str) -> Result<bool> {
        if server_id.is_empty() {
            return Ok(false);
        }
        let before = self.store.get("backup_server_id")?;
        let other = before.as_deref().is_some_and(|b| b != server_id);
        if other {
            self.store.reset_backups()?;
        }
        if before.as_deref() != Some(server_id) {
            self.store.set("backup_server_id", server_id)?;
        }
        Ok(other)
    }

    pub fn client(&self) -> Result<Client> {
        self.client
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or(CoreError::NotPaired)
    }

    /// The server address currently in use (fails over between the known addresses).
    pub fn server_url(&self) -> Option<String> {
        self.client.read().ok()?.as_ref().map(|c| c.base_url())
    }

    /// Every known address of the paired server, the paired one first.
    pub fn server_urls(&self) -> Vec<String> {
        self.client
            .read()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.base_urls()))
            .unwrap_or_default()
    }

    /// Pairs using a pairing link (see [`parse_pair_url`]). Returns the server URL and the pairing;
    /// the caller stores the token securely and then calls [`Core::set_session`].
    pub async fn pair(
        &self,
        pair_url: &str,
        device: DeviceHello,
    ) -> Result<(String, PairResponse)> {
        let (server, code) = parse_pair_url(pair_url)?;
        let c = Client::new(&server, None)?;
        let resp = c.pair(&code, device).await?;
        Ok((c.base_url(), resp))
    }

    pub async fn login(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        device: DeviceHello,
    ) -> Result<DeviceLogin> {
        let c = Client::new(server_url, None)?;
        let r = c
            .login(&LoginRequest {
                username: username.into(),
                password: password.into(),
                device: Some(device),
            })
            .await?;
        Self::device_login(r)
    }

    pub async fn login_mfa(
        &self,
        server_url: &str,
        mfa_token: &str,
        method: &str,
        code: &str,
    ) -> Result<DeviceLogin> {
        let c = Client::new(server_url, None)?;
        let r = c
            .mfa(&MfaRequest {
                mfa_token: mfa_token.into(),
                method: method.into(),
                code: Some(code.into()),
                passkey: None,
            })
            .await?;
        Self::device_login(r)
    }

    fn device_login(r: LoginResponse) -> Result<DeviceLogin> {
        match (r.status, r.device) {
            (LoginStatus::Ok, Some(p)) => Ok(DeviceLogin::Paired(p)),
            (LoginStatus::MfaRequired, _) => Ok(DeviceLogin::MfaRequired {
                mfa_token: r.mfa_token.unwrap_or_default(),
                methods: r.methods,
            }),
            _ => Err(CoreError::Other(
                "The server didn't return a device token.".into(),
            )),
        }
    }

    // --- backup -------------------------------------------------------------

    pub fn enqueue(&self, items: &[LocalItem]) -> Result<u64> {
        self.store.enqueue(items)
    }

    /// Runs the backup queue to completion (or until cancelled / paused). Only one run at a time.
    pub async fn run_backup(
        &self,
        opener: Arc<dyn FileOpener>,
        listener: Arc<dyn BackupListener>,
    ) -> Result<BackupSummary> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(BackupSummary {
                stopped_reason: Some("A backup is already running.".into()),
                ..Default::default()
            });
        }
        self.cancel.store(false, Ordering::SeqCst);
        let result = async {
            let client = self.client()?;
            backup::Engine {
                client: &client,
                store: &self.store,
                opener,
                listener,
                cancel: &self.cancel,
            }
            .run()
            .await
        }
        .await;
        self.running.store(false, Ordering::SeqCst);
        result
    }

    pub fn cancel_backup(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Asks the server to re-hash backed-up files on disk; returns the ids safe to delete on the
    /// phone. Only files backed up as they are now count: one edited since stays.
    pub async fn verify_for_free_up(&self, local: &[ItemVersion]) -> Result<Vec<String>> {
        let mut items = vec![];
        for it in local {
            if let Some(h) = self.store.done_hash(it)? {
                items.push(VerifyItem {
                    local_id: it.local_id.clone(),
                    hash: h,
                });
            }
        }
        if items.is_empty() {
            return Ok(vec![]);
        }
        let client = self.client()?;
        let mut verified = vec![];
        for chunk in items.chunks(200) {
            verified.extend(client.verify(chunk.to_vec()).await?.verified);
        }
        Ok(verified)
    }

    // --- listing ------------------------------------------------------------

    /// Pulls listing changes since the last sync. Returns how many rows changed.
    pub async fn sync_listing(&self) -> Result<u64> {
        let client = self.client()?;
        let mut changed = 0u64;
        loop {
            let cache_id = self.store.get("listing_cache_id")?.unwrap_or_default();
            let since: i64 = self
                .store
                .get("listing_seq")?
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let ch = client.changes(&cache_id, since, 5000).await?;
            changed += (ch.items.len() + ch.deleted.len()) as u64;
            self.store.apply_changes(&ch)?;
            if !ch.more {
                break;
            }
        }
        if let Ok(me) = client.me().await {
            self.store.set("me", &serde_json::to_string(&me)?)?;
        }
        Ok(changed)
    }

    /// Libraries and user as last seen by [`Core::sync_listing`].
    pub fn cached_me(&self) -> Option<Me> {
        self.store
            .get("me")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// Moves photos this phone backed up to the Trash on the PC and drops them from the local
    /// listing. Returns each one with the phone's own id for it, to delete the phone's copy too.
    pub async fn trash_items(&self, uids: Vec<String>) -> Result<Vec<PhoneTrashed>> {
        let r = self.client()?.trash(uids, false).await?;
        let gone: Vec<String> = r.trashed.iter().map(|t| t.uid.clone()).collect();
        self.store.forget_items(&gone)?;
        Ok(r.trashed)
    }

    /// Which of these this phone may delete (nothing moves).
    pub async fn trash_check(&self, uids: Vec<String>) -> Result<PhoneTrashResult> {
        self.client()?.trash(uids, true).await
    }

    /// Turns a photo or video on the PC `degrees` clockwise (it keeps its dates), and puts the
    /// item as it is now (a new thumbnail version, its new shape) in the local listing.
    pub async fn rotate(&self, uid: &str, degrees: i32) -> Result<ItemSummary> {
        let op: String = rand::random::<[u8; 16]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let it = self.client()?.rotate(uid, degrees, &op).await?;
        self.store.put_items(std::slice::from_ref(&it))?;
        Ok(it)
    }

    pub async fn set_favorite(&self, uid: &str, on: bool) -> Result<()> {
        self.store.set_favorite_local(uid, on)?;
        let r = self.client()?.set_favorite(uid, on).await;
        if r.is_err() {
            self.store.set_favorite_local(uid, !on)?;
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_opens_and_requires_pairing() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        assert!(matches!(core.client(), Err(CoreError::NotPaired)));
        core.set_session(
            "http://127.0.0.1:1",
            "t",
            &["https://photos.example.com".into()],
        )
        .unwrap();
        assert_eq!(core.server_urls().len(), 2);
        assert_eq!(core.server_url().as_deref(), Some("http://127.0.0.1:1"));
    }

    #[test]
    fn a_different_server_gets_asked_about_every_photo() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let photo = LocalItem {
            local_id: "a".into(),
            name: "a.jpg".into(),
            size: 10,
            modified_at: 1000,
            taken_at: None,
            mime: None,
            source_dir: None,
        };
        let now = ItemVersion {
            local_id: "a".into(),
            size: 10,
            modified_at: 1000,
        };
        core.store.enqueue(std::slice::from_ref(&photo)).unwrap();
        core.store.put_hash("a", 10, 1000, "h1").unwrap();
        core.store.mark_done("a", "h1", Some("2026/a.jpg")).unwrap();
        // A phone that kept no record of its server yet (paired before this) just notes it.
        assert!(!core.paired_with("pc-1").unwrap());
        assert!(!core.paired_with("pc-1").unwrap());
        assert_eq!(
            core.store.backed_up(std::slice::from_ref(&now)).unwrap(),
            vec![true]
        );
        assert_eq!(core.store.enqueue(std::slice::from_ref(&photo)).unwrap(), 0);
        // Signed out, then paired with another PC: nothing counts as backed up there.
        assert!(core.paired_with("pc-2").unwrap());
        assert_eq!(
            core.store.backed_up(std::slice::from_ref(&now)).unwrap(),
            vec![false]
        );
        assert_eq!(
            core.store.enqueue(std::slice::from_ref(&photo)).unwrap(),
            1,
            "asked about again"
        );
        assert!(
            !core.paired_with("").unwrap(),
            "an unknown id changes nothing"
        );
    }
}
