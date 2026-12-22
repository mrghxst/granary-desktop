//! Server, account and profile management for the UI (Phase 4, ADR-0004). The WebView only ever sees the views
//! below: no access, refresh or profile token crosses the IPC boundary. Passwords and PINs arrive as command
//! arguments and are wrapped in [`Secret`] immediately.
use crate::shim::{AppHandle, Emitter, State};
use granary_silo_api::api::{ImageData, resolve_artwork_url};
use granary_silo_api::credentials::CredentialStore;
use granary_silo_api::registry::{Registry, ServerRecord};
use granary_silo_api::{ApiError, ProfileAuth, Secret, Session, SiloApi, probe};
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Event sent when the server rejects a stored session (refresh 401/403); payload [`RevokedEvent`].
pub const EVENT_REVOKED: &str = "auth://revoked";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RevokedEvent {
    pub server_id: String,
}

/// Error shape every command returns; the UI translates `code` (see `src/lib/errors.ts`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    /// Problem identifier (final segment of the problem `type`), for diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl From<ApiError> for CommandError {
    fn from(e: ApiError) -> Self {
        let retry_after = match &e {
            ApiError::Http { retry_after, .. } => *retry_after,
            _ => None,
        };
        Self {
            code: e.code().to_owned(),
            // Error texts can quote server data (a redirect location, a problem detail); the UI shows them and the
            // log viewer may too, so they get the same redaction as log lines.
            message: crate::redact::redact(&e.to_string()).into_owned(),
            status: e.status(),
            retry_after,
            problem: e.problem_id().map(str::to_owned),
        }
    }
}

impl CommandError {
    pub(crate) fn plain(code: &str, message: String) -> Self {
        Self {
            code: code.to_owned(),
            message: crate::redact::redact(&message).into_owned(),
            status: None,
            retry_after: None,
            problem: None,
        }
    }
    /// A request from the UI that cannot be valid (code `invalid_request`).
    pub fn invalid(message: String) -> Self {
        Self::plain("invalid_request", message)
    }
    /// A local file could not be read or written (code `storage`).
    pub fn storage(message: String) -> Self {
        Self::plain("storage", message)
    }
    /// A host-side failure that is not the user's or the server's (code `internal`).
    pub fn internal(message: String) -> Self {
        Self::plain("internal", message)
    }
}

pub(crate) type CmdResult<T> = Result<T, CommandError>;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub user_id: String,
    pub username: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    pub server_id: String,
    pub origin: String,
    pub server_version: String,
    pub untested: bool,
    pub insecure: bool,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProbeView {
    pub origin: String,
    pub server_id: String,
    pub server_version: String,
    pub api_major: i64,
    pub untested: bool,
    pub insecure: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported_origin: Option<String>,
    /// Already saved (same `server_id`); adding it again updates the address.
    pub known: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LoginView {
    pub account: AccountView,
    pub password_change_required: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub id: String,
    pub name: String,
    pub has_pin: bool,
    pub is_child: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    pub id: String,
    pub name: String,
    pub kind: String,
}

fn untested(digest: &str) -> bool {
    !granary_silo_api::TESTED_CONTRACT_DIGESTS.contains(&digest)
}

#[derive(Clone)]
pub struct SaveTarget {
    pub session: Arc<Session>,
    pub profile: String,
}

pub struct SiloState {
    selected: std::sync::RwLock<Option<(String, std::sync::Weak<Session>)>>,
    /// Counts profile choices: a slow PIN check must not undo a later one.
    choices: std::sync::atomic::AtomicU64,
    api: Arc<dyn SiloApi>,
    store: Arc<dyn CredentialStore>,
    registry_path: PathBuf,
    registry: Mutex<Registry>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

impl SiloState {
    pub fn new(api: Arc<dyn SiloApi>, store: Arc<dyn CredentialStore>, registry_path: PathBuf) -> Self {
        let registry = Registry::load(&registry_path);
        Self {
            api,
            store,
            registry_path,
            registry: Mutex::new(registry),
            selected: Default::default(),
            choices: Default::default(),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn save_target(&self, server: &str) -> Option<SaveTarget> {
        let selected = self.selected.read().ok()?;
        let (id, weak) = selected.as_ref()?;
        if server != id {
            return None;
        }
        let session = weak.upgrade()?;
        Some(SaveTarget {
            profile: session.profile()?.id,
            session,
        })
    }

    /// The credential store (Windows Credential Manager in release builds), for app-level secrets such as the
    /// optional Seekr API key.
    pub fn credentials(&self) -> Arc<dyn CredentialStore> {
        self.store.clone()
    }

    fn view(r: &ServerRecord, active: Option<&str>) -> ServerView {
        ServerView {
            server_id: r.server_id.clone(),
            origin: r.origin.clone(),
            server_version: r.server_version.clone(),
            untested: untested(&r.contract_digest),
            insecure: r.origin.starts_with("http://"),
            active: active == Some(r.server_id.as_str()),
            account: r.account.as_ref().map(|a| AccountView {
                user_id: a.user_id.clone(),
                username: a.username.clone(),
            }),
            last_profile_id: r.last_profile_id.clone(),
        }
    }

    async fn update_registry<T>(&self, f: impl FnOnce(&mut Registry) -> T) -> CmdResult<T> {
        let mut reg = self.registry.lock().await;
        // What is in memory changes only with the file.
        let mut next = reg.clone();
        let out = f(&mut next);
        next.save(&self.registry_path)?;
        *reg = next;
        Ok(out)
    }

    /// For what already happened (signed in, signed out, removed): memory follows even if the file cannot be written.
    async fn record_change<T>(&self, f: impl FnOnce(&mut Registry) -> T) -> (T, CmdResult<()>) {
        let mut reg = self.registry.lock().await;
        let out = f(&mut reg);
        (out, reg.save(&self.registry_path).map_err(Into::into))
    }

    pub async fn servers(&self) -> Vec<ServerView> {
        let reg = self.registry.lock().await;
        reg.servers
            .iter()
            .map(|r| Self::view(r, reg.active.as_deref()))
            .collect()
    }

    pub async fn probe(&self, url: &str) -> CmdResult<ProbeView> {
        let p = probe(self.api.as_ref(), url).await?;
        let known = self.registry.lock().await.get(&p.server_id).is_some();
        Ok(ProbeView {
            origin: p.origin,
            server_id: p.server_id,
            server_version: p.info.server_version,
            api_major: p.info.api_major,
            untested: p.untested,
            insecure: p.insecure,
            reported_origin: p.reported_origin,
            known,
        })
    }

    pub async fn add(&self, url: &str) -> CmdResult<ServerView> {
        let p = probe(self.api.as_ref(), url).await?;
        let previous = self.registry.lock().await.get(&p.server_id).cloned();
        if let Some(prev) = previous.filter(|r| r.origin != p.origin && r.account.is_some()) {
            // Same server id at a new address: the id comes from a public endpoint, so the stored refresh token must
            // not follow it. Revoke it at the old origin and forget it; the user signs in again (review phase-4 H1).
            tracing::info!(server_id = %p.server_id, "server address changed; signing out of the old address");
            self.sign_out(&prev.server_id).await?;
        }
        let record = ServerRecord {
            server_id: p.server_id.clone(),
            origin: p.origin,
            server_version: p.info.server_version,
            contract_digest: p.info.contract_digest,
            account: None,
            last_profile_id: None,
        };
        tracing::info!(server_id = %p.server_id, untested = p.untested, "server saved");
        self.update_registry(|reg| {
            let saved = reg.upsert(record).clone();
            Self::view(&saved, reg.active.as_deref())
        })
        .await
    }

    pub async fn remove(&self, server_id: &str) -> CmdResult<()> {
        if let Ok(session) = self.session(server_id).await {
            session.logout().await;
        }
        self.sessions.lock().await.remove(server_id);
        let (removed, saved) = self.record_change(|reg| reg.remove(server_id)).await;
        if let Some(acc) = removed.and_then(|r| r.account) {
            self.store
                .delete(&granary_silo_api::credentials::account_key(server_id, &acc.user_id))?;
        }
        saved
    }

    pub async fn activate(&self, server_id: &str) -> CmdResult<()> {
        self.update_registry(|reg| {
            if reg.get(server_id).is_none() {
                return Err(ApiError::UnknownServer(server_id.to_owned()));
            }
            reg.active = Some(server_id.to_owned());
            Ok(())
        })
        .await?
        .map_err(Into::into)
    }

    fn record(reg: &Registry, server_id: &str) -> Result<ServerRecord, ApiError> {
        reg.get(server_id)
            .cloned()
            .ok_or_else(|| ApiError::UnknownServer(server_id.to_owned()))
    }

    pub async fn login(&self, server_id: &str, username: &str, password: Secret) -> CmdResult<LoginView> {
        let record = Self::record(&*self.registry.lock().await, server_id)?;
        // One account per server: the previous session ends once the new password is accepted, so its credential does
        // not linger (M2) and a typo signs nobody out.
        let previous = match &record.account {
            Some(_) => self.session(server_id).await.ok(),
            None => None,
        };
        let (session, user) = Session::login_replacing(
            self.api.clone(),
            self.store.clone(),
            &record.origin,
            server_id,
            username.trim(),
            &password,
            previous.as_deref(),
        )
        .await?;
        let account = session.account().clone();
        if let Some(old) = record
            .account
            .filter(|a| previous.is_none() && a.user_id != account.user_id)
        {
            self.store
                .delete(&granary_silo_api::credentials::account_key(server_id, &old.user_id))?;
        }
        self.sessions
            .lock()
            .await
            .insert(server_id.to_owned(), Arc::new(session));
        let ((), saved) = self
            .record_change(|reg| {
                if let Some(r) = reg.get_mut(server_id) {
                    r.account = Some(account.clone());
                    r.last_profile_id = None;
                }
                reg.active = Some(server_id.to_owned());
            })
            .await;
        if let Err(e) = saved {
            tracing::warn!(code = %e.code, "server list not saved; the sign-in lasts until Granary closes");
        }
        tracing::info!(server_id, user_id = %account.user_id, "signed in");
        Ok(LoginView {
            account: AccountView {
                user_id: account.user_id,
                username: account.username,
            },
            password_change_required: user.password_change_required,
        })
    }

    pub async fn logout(&self, server_id: &str) -> CmdResult<()> {
        self.sign_out(server_id).await
    }

    /// Revoke the server session (best effort, at the origin it was issued for), delete the stored credential and
    /// clear the account.
    async fn sign_out(&self, server_id: &str) -> CmdResult<()> {
        if let Ok(session) = self.session(server_id).await {
            session.logout().await;
        }
        let account = self
            .registry
            .lock()
            .await
            .get(server_id)
            .and_then(|r| r.account.clone());
        if let Some(acc) = account {
            self.store
                .delete(&granary_silo_api::credentials::account_key(server_id, &acc.user_id))?;
        }
        self.forget_account(server_id, None).await
    }

    /// The live session for a server, resuming it from the credential store after a restart.
    async fn session(&self, server_id: &str) -> Result<Arc<Session>, ApiError> {
        let mut sessions = self.sessions.lock().await;
        if let Some(s) = sessions.get(server_id) {
            return Ok(s.clone());
        }
        let record = Self::record(&*self.registry.lock().await, server_id)?;
        let account = record.account.ok_or(ApiError::NotSignedIn)?;
        let Some(session) = Session::resume(self.api.clone(), self.store.clone(), &record.origin, server_id, account)?
        else {
            let mut reg = self.registry.lock().await;
            if let Some(record) = reg.get_mut(server_id) {
                record.account = None;
                record.last_profile_id = None;
            }
            if let Err(e) = reg.save(&self.registry_path) {
                tracing::warn!(code = e.code(), "server list not saved");
            }
            return Err(ApiError::NotSignedIn);
        };
        let session = Arc::new(session);
        sessions.insert(server_id.to_owned(), session.clone());
        Ok(session)
    }

    async fn forget_account(&self, server_id: &str, expected: Option<&Arc<Session>>) -> CmdResult<()> {
        let mut sessions = self.sessions.lock().await;
        if let Some(old) = expected
            && !sessions.get(server_id).is_some_and(|s| Arc::ptr_eq(s, old))
        {
            return Err(CommandError::plain("session_changed", "Session changed".into()));
        }
        sessions.remove(server_id);
        self.record_change(|reg| {
            if let Some(r) = reg.get_mut(server_id) {
                r.account = None;
                r.last_profile_id = None;
            }
        })
        .await
        .1
    }

    /// Map session-level outcomes: a revoked or missing credential clears the account so the UI shows sign-in.
    async fn settle<T>(&self, server_id: &str, source: &Arc<Session>, r: Result<T, ApiError>) -> CmdResult<T> {
        match r {
            Err(e @ (ApiError::SignedOut | ApiError::NotSignedIn)) => {
                tracing::warn!(server_id, code = e.code(), "session ended");
                match self.forget_account(server_id, Some(source)).await {
                    Err(changed) if changed.code == "session_changed" => return Err(changed),
                    // The list could not be written: signing in again is still what is needed.
                    Err(e) => tracing::warn!(code = %e.code, "server list not saved"),
                    Ok(()) => {}
                }
                Err(e.into())
            }
            other => other.map_err(Into::into),
        }
    }

    pub async fn profiles(&self, server_id: &str) -> CmdResult<Vec<ProfileView>> {
        let profiles = self
            .with_session(server_id, |s| async move { s.profiles().await })
            .await?;
        Ok(profiles
            .into_iter()
            .map(|p| ProfileView {
                id: p.id,
                name: p.name,
                has_pin: p.has_pin,
                is_child: p.is_child,
            })
            .collect())
    }

    pub async fn select_profile(&self, server_id: &str, profile_id: &str, pin: Option<Secret>) -> CmdResult<()> {
        use std::sync::atomic::Ordering::SeqCst;
        let choice = self.choices.fetch_add(1, SeqCst) + 1;
        let s = self.session(server_id).await?;
        let profile = self
            .settle(server_id, &s, s.unlock_profile(profile_id, pin.as_ref()).await)
            .await?;
        if self.choices.load(SeqCst) != choice {
            return Err(CommandError::plain("session_changed", "Session changed".into()));
        }
        s.set_profile(Some(profile));
        if let Ok(mut selected) = self.selected.write() {
            *selected = Some((server_id.to_owned(), Arc::downgrade(&s)));
        }
        let saved = self
            .update_registry(|reg| {
                if let Some(r) = reg.get_mut(server_id) {
                    r.last_profile_id = Some(profile_id.to_owned());
                }
            })
            .await;
        if let Err(e) = saved {
            tracing::warn!(code = %e.code, "the last profile was not saved");
        }
        Ok(())
    }

    /// The profile selected in this run, if any (the PIN of a locked profile is asked again after a restart).
    pub async fn selected_profile(&self, server_id: &str) -> Option<ProfileAuth> {
        self.sessions.lock().await.get(server_id).and_then(|s| s.profile())
    }

    /// Run a request on the server's live session with the usual sign-out handling.
    pub async fn with_session<T, F, Fut>(&self, server_id: &str, f: F) -> CmdResult<T>
    where
        F: FnOnce(Arc<Session>) -> Fut,
        Fut: Future<Output = Result<T, ApiError>>,
    {
        let s = self.session(server_id).await?;
        self.settle(server_id, &s, f(s.clone()).await).await
    }

    /// Fetch an artwork reference for a saved server. No credential is attached (presigned links), and the reference
    /// must resolve to the server origin or an `https` URL.
    pub async fn artwork(&self, server_id: &str, reference: &str) -> CmdResult<ImageData> {
        let origin = Self::record(&*self.registry.lock().await, server_id)?.origin;
        let url = resolve_artwork_url(&origin, reference)?;
        Ok(self.api.fetch_image(&url).await?)
    }

    pub async fn libraries(&self, server_id: &str) -> CmdResult<Vec<LibraryView>> {
        let mut libs = self
            .with_session(server_id, |s| async move { s.libraries().await })
            .await?;
        libs.sort_by_key(|l| l.sort_order);
        Ok(libs
            .into_iter()
            .map(|l| LibraryView {
                id: l.id,
                name: l.name,
                kind: l.kind,
            })
            .collect())
    }
}

fn emit_if_revoked<T>(app: &AppHandle, server_id: &str, r: &CmdResult<T>) {
    if let Err(e) = r
        && e.code == "signed_out"
        && let Err(err) = app.emit(
            EVENT_REVOKED,
            RevokedEvent {
                server_id: server_id.to_owned(),
            },
        )
    {
        tracing::warn!(error = %err, "could not emit auth://revoked");
    }
}

pub async fn servers_list(state: State<'_, SiloState>) -> CmdResult<Vec<ServerView>> {
    Ok(state.servers().await)
}

pub async fn servers_probe(state: State<'_, SiloState>, url: String) -> CmdResult<ProbeView> {
    state.probe(&url).await
}

pub async fn servers_add(state: State<'_, SiloState>, url: String) -> CmdResult<ServerView> {
    state.add(&url).await
}

pub async fn servers_remove(state: State<'_, SiloState>, server_id: String) -> CmdResult<()> {
    state.remove(&server_id).await
}

pub async fn servers_activate(state: State<'_, SiloState>, server_id: String) -> CmdResult<()> {
    state.activate(&server_id).await
}

pub async fn auth_login(
    state: State<'_, SiloState>,
    server_id: String,
    username: String,
    password: String,
) -> CmdResult<LoginView> {
    state.login(&server_id, &username, Secret::new(password)).await
}

pub async fn auth_logout(state: State<'_, SiloState>, server_id: String) -> CmdResult<()> {
    state.logout(&server_id).await
}

pub async fn profiles_list(
    app: AppHandle,
    state: State<'_, SiloState>,
    server_id: String,
) -> CmdResult<Vec<ProfileView>> {
    let r = state.profiles(&server_id).await;
    emit_if_revoked(&app, &server_id, &r);
    r
}

pub async fn profiles_select(
    app: AppHandle,
    state: State<'_, SiloState>,
    server_id: String,
    profile_id: String,
    pin: Option<String>,
) -> CmdResult<()> {
    let r = state
        .select_profile(&server_id, &profile_id, pin.map(Secret::new))
        .await;
    emit_if_revoked(&app, &server_id, &r);
    r
}

pub async fn libraries_list(
    app: AppHandle,
    state: State<'_, SiloState>,
    server_id: String,
) -> CmdResult<Vec<LibraryView>> {
    let r = state.libraries(&server_id).await;
    emit_if_revoked(&app, &server_id, &r);
    r
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;
    use granary_silo_api::credentials::MemoryStore;
    use granary_silo_api::mock::MockSiloApi;

    fn temp_registry() -> PathBuf {
        std::env::temp_dir()
            .join(format!("granary-silo-{}", std::process::id()))
            .join(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""))
            .join("servers.json")
    }

    fn state() -> (Arc<MockSiloApi>, Arc<MemoryStore>, SiloState, PathBuf) {
        let api = Arc::new(MockSiloApi::demo());
        let store = Arc::new(MemoryStore::default());
        let path = temp_registry();
        let _ = std::fs::remove_file(&path);
        let s = SiloState::new(api.clone(), store.clone(), path.clone());
        (api, store, s, path)
    }

    #[test]
    fn command_errors_are_redacted() {
        let e = CommandError::from(ApiError::Redirected {
            location: "https://sso.example/cb?token=abc123&x=1".into(),
        });
        assert_eq!(e.code, "redirected");
        assert!(!e.message.contains("abc123"), "{}", e.message);
        assert!(
            !CommandError::internal("loadfile http://127.0.0.1:1/r/0123456789abcdef0123456789abcdef/a".into())
                .message
                .contains("0123456789abcdef0123456789abcdef")
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn add_login_profile_libraries_logout() -> Result<(), CommandError> {
        let (api, store, s, path) = state();
        let probe = s.probe("http://mock.example:8096").await?;
        assert!(probe.insecure && !probe.known);
        let server = s.add("http://mock.example:8096/").await?;
        assert!(server.active && server.account.is_none());
        assert!(s.probe("http://mock.example:8096").await?.known);
        let id = server.server_id;

        let err = s.login(&id, "alice", Secret::new("wrong")).await.unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
        let login = s.login(&id, " alice ", Secret::new("pw")).await?;
        assert_eq!(login.account.username, "alice");
        assert_eq!(store.len(), 1);

        let profiles = s.profiles(&id).await?;
        assert_eq!(profiles.len(), 2);
        let err = s.select_profile(&id, "2", Some(Secret::new("9999"))).await.unwrap_err();
        assert_eq!(err.code, "wrong_pin");
        s.select_profile(&id, "2", Some(Secret::new("1234"))).await?;
        let libs = s.libraries(&id).await?;
        assert_eq!(libs.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Shows"]);

        // Registry persisted: a fresh state (app restart) resumes from the credential store.
        let s2 = SiloState::new(api.clone(), store.clone(), path.clone());
        let servers = s2.servers().await;
        assert_eq!(servers[0].last_profile_id.as_deref(), Some("2"));
        assert!(s2.selected_profile(&id).await.is_none(), "PIN profile is not restored");
        s2.select_profile(&id, "1", None).await?;
        assert_eq!(s2.libraries(&id).await?.len(), 4);

        s2.logout(&id).await?;
        assert!(store.is_empty());
        assert!(s2.servers().await[0].account.is_none());
        assert_eq!(s2.libraries(&id).await.unwrap_err().code, "not_signed_in");
        s2.remove(&id).await?;
        assert!(s2.servers().await.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unwritable_server_list_still_follows_sign_in_and_removal() -> Result<(), CommandError> {
        let (_, store, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        // A folder in the file's place: every save fails.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir_all(path.join("in-the-way")).unwrap();
        s.login(&id, "alice", Secret::new("pw")).await?;
        assert!(s.servers().await[0].account.is_some());
        assert_eq!(s.remove(&id).await.unwrap_err().code, "storage");
        assert!(s.servers().await.is_empty() && store.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn new_address_signs_out_and_forgets_credential() -> Result<(), CommandError> {
        let (api, store, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        s.login(&id, "alice", Secret::new("pw")).await?;
        assert_eq!(store.len(), 1);
        // Same server id reported at another address (look-alike server or plain-http LAN address).
        let moved = s.add("http://192.0.2.10:8096").await?;
        assert_eq!(moved.server_id, id);
        assert!(moved.account.is_none(), "account must not follow the server id");
        assert!(store.is_empty(), "refresh token deleted");
        assert_eq!(api.live_sessions(), 0, "old session revoked");
        assert_eq!(s.libraries(&id).await.unwrap_err().code, "not_signed_in");
        // Re-adding at the same address keeps the account.
        s.login(&id, "alice", Secret::new("pw")).await?;
        assert!(s.add("http://192.0.2.10:8096/").await?.account.is_some());
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn signing_in_again_ends_previous_session() -> Result<(), CommandError> {
        let (api, store, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        s.login(&id, "alice", Secret::new("pw")).await?;
        s.login(&id, "alice", Secret::new("pw")).await?;
        assert_eq!(store.len(), 1);
        assert_eq!(api.live_sessions(), 1, "previous session revoked");
        let err = s.login(&id, "alice", Secret::new("typo")).await.unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
        assert_eq!(s.profiles(&id).await?.len(), 2, "a wrong password signs nobody out");
        // The stored credential is the new session's: a restart resumes it.
        let restarted = SiloState::new(api.clone(), store.clone(), path.clone());
        assert_eq!(restarted.profiles(&id).await?.len(), 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaced_session_cannot_clear_login_or_save_as_another_profile() -> Result<(), CommandError> {
        let (api, store, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        s.login(&id, "alice", Secret::new("pw")).await?;
        let s = SiloState::new(api.clone(), store.clone(), path.clone());
        let old = s.session(&id).await?;
        api.revoke_all_sessions();
        s.login(&id, "alice", Secret::new("pw")).await?;
        assert_eq!(
            s.settle::<()>(&id, &old, Err(ApiError::SignedOut))
                .await
                .unwrap_err()
                .code,
            "session_changed"
        );
        let s = SiloState::new(api, store, path.clone());
        assert_eq!(s.profiles(&id).await?.len(), 2);
        s.select_profile(&id, "1", None).await?;
        let save = s.save_target(&id).unwrap();
        s.select_profile(&id, "2", Some(Secret::new("1234"))).await?;
        assert!(matches!(
            save.session.sync_title_progress(&save.profile, "m1", 1, 2).await,
            Err(ApiError::ProfileRequired)
        ));
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn blank_or_invalid_seekr_replacement_keeps_the_stored_key() -> Result<(), CommandError> {
        use crate::seekr::{KEY_NAME, SeekrState, seekr_key_set, seekr_key_status};
        let (_, store, s, _) = state();
        let seekr = SeekrState::default();
        store.set(KEY_NAME, &Secret::new("fixture"))?;
        for key in ["   ", "invalid value"] {
            assert!(!seekr_key_set(State(&s), State(&seekr), Some(key.into())).await?);
            assert!(seekr_key_status(State(&s)).await?);
        }
        seekr_key_set(State(&s), State(&seekr), None).await?;
        assert!(!seekr_key_status(State(&s)).await?);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn revoked_session_clears_account() -> Result<(), CommandError> {
        let (api, store, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        s.login(&id, "alice", Secret::new("pw")).await?;
        api.revoke_all_sessions();
        let err = s.libraries(&id).await.unwrap_err();
        assert_eq!(err.code, "signed_out");
        assert!(store.is_empty());
        assert!(s.servers().await[0].account.is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn catalog_and_artwork_through_state() -> Result<(), CommandError> {
        let (_, _, s, path) = state();
        let id = s.add("https://mock.example").await?.server_id;
        s.login(&id, "alice", Secret::new("pw")).await?;
        let err = s
            .with_session(&id, |x| async move { x.home_sections().await })
            .await
            .unwrap_err();
        assert_eq!(err.code, "profile_required");
        s.select_profile(&id, "1", None).await?;
        let sections = s.with_session(&id, |x| async move { x.home_sections().await }).await?;
        let poster = sections[0].items[0].poster_url.clone().unwrap_or_default();
        let img = s.artwork(&id, &poster).await?;
        assert_eq!(img.content_type, "image/png");
        assert_eq!(
            s.artwork(&id, "file:///C:/x.png").await.unwrap_err().code,
            "bad_artwork_url"
        );
        assert_eq!(s.artwork("unknown", &poster).await.unwrap_err().code, "unknown_server");
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
        Ok(())
    }

    #[test]
    fn command_errors_serialise_camel_case() {
        let e = CommandError::from(ApiError::Http {
            status: 503,
            problem: None,
            retry_after: Some(7),
        });
        let v = serde_json::to_value(e).unwrap_or_default();
        assert_eq!(v["code"], "unavailable");
        assert_eq!(v["retryAfter"], 7);
        assert_eq!(v["status"], 503);
    }
}
