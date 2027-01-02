//! Server list, adding a server, sign-in and the profile picker.
use crate::app::{ctx, error_detail, navigate, navigate_replace, navigate_reset, needs_sign_in, spawn, spawn_page};
use crate::nav::Route;
use crate::silo::{self, CommandError, ServerView};
use crate::{AppWindow, Connect, ProfileRow, ServerRow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::atomic::{AtomicU64, Ordering};

fn set_error(w: &AppWindow, e: Option<&CommandError>) {
    let c = w.global::<Connect>();
    c.set_error_code(e.map(|e| e.code.clone()).unwrap_or_default().into());
    c.set_error_detail(e.map(error_detail).unwrap_or_default().into());
}

fn server_row(s: &ServerView) -> ServerRow {
    ServerRow {
        id: s.server_id.clone().into(),
        origin: s.origin.clone().into(),
        signed_in: s.account.is_some(),
        username: s
            .account
            .as_ref()
            .map(|a| a.username.clone())
            .unwrap_or_default()
            .into(),
        untested: s.untested,
        insecure: s.insecure,
    }
}

/// At startup: straight back into the server and profile used last, else the server list.
pub fn start(_w: &AppWindow) {
    spawn(
        async {
            // Debug mock runs (GRANARY_MOCK_SERVER=1) start signed in as the mock's fixture user, as the WebView
            // build's scripts did; the in-memory credential store forgets it at exit.
            if crate::mock_mode()
                && let Some(s) = silo::servers_list(ctx().state())
                    .await
                    .ok()
                    .and_then(|l| l.into_iter().next())
            {
                let _ = silo::auth_login(ctx().state(), s.server_id, "alice".into(), "pw".into()).await;
            }
            silo::servers_list(ctx().state()).await
        },
        |_, r| {
            let last = r
                .ok()
                .and_then(|l| l.into_iter().find(|s| s.active && s.account.is_some()));
            match last {
                Some(s) => {
                    ctx().set_server(&s.server_id);
                    navigate_reset(Route::Profiles {
                        server: s.server_id,
                        auto: true,
                    });
                }
                None => navigate_reset(Route::Servers),
            }
        },
    );
}

pub fn load_servers(w: &AppWindow) {
    let c = w.global::<Connect>();
    c.set_loading(true);
    c.set_confirm_remove("".into());
    set_error(w, None);
    let info = ctx().state::<crate::commands::AppInfo>();
    c.set_status(
        match &info.libmpv.error {
            None => format!(
                "nuaro {} · libmpv {}",
                info.version,
                info.libmpv.api_version.clone().unwrap_or_default()
            ),
            Some(e) => format!("nuaro {} · libmpv: {e}", info.version),
        }
        .into(),
    );
    spawn_page(silo::servers_list(ctx().state()), |w, r| {
        let c = w.global::<Connect>();
        c.set_loading(false);
        match r {
            Ok(list) => c.set_servers(ModelRc::new(VecModel::from(
                list.iter().map(server_row).collect::<Vec<_>>(),
            ))),
            Err(e) => set_error(w, Some(&e)),
        }
        crate::commands::app_ready();
    });
}

pub fn load_add(w: &AppWindow) {
    let c = w.global::<Connect>();
    c.set_url("".into());
    c.set_probing(false);
    c.set_adding(false);
    c.set_probed(false);
    set_error(w, None);
}

pub fn load_login(w: &AppWindow, server: &str, revoked: bool) {
    let c = w.global::<Connect>();
    c.set_login_revoked(revoked);
    c.set_username("".into());
    c.set_login_busy(false);
    c.set_password_change(false);
    c.set_login_server("".into());
    set_error(w, None);
    let id = server.to_owned();
    spawn_page(silo::servers_list(ctx().state()), move |w, r| {
        if let Some(s) = r.ok().and_then(|l| l.into_iter().find(|s| s.server_id == id)) {
            w.global::<Connect>().set_login_server(shown(&s.origin).into());
        }
        crate::commands::app_ready();
    });
}

/// A server's address as people say it. Without encryption the `http://` stays.
fn shown(origin: &str) -> &str {
    origin.strip_prefix("https://").unwrap_or(origin)
}

fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

pub fn load_profiles(w: &AppWindow, server: &str, auto: bool) {
    ctx().set_server(server);
    let c = w.global::<Connect>();
    c.set_profiles_loading(true);
    c.set_profiles(ModelRc::default());
    c.set_pin_for("".into());
    c.set_profile_busy(false);
    c.set_login_server("".into());
    set_error(w, None);
    let id = server.to_owned();
    let app = ctx().app.clone();
    spawn_page(
        async move {
            let srv = silo::servers_list(ctx().state())
                .await
                .ok()
                .and_then(|l| l.into_iter().find(|s| s.server_id == id));
            let origin = srv.as_ref().map(|s| s.origin.clone()).unwrap_or_default();
            let last = if auto {
                srv.and_then(|s| s.last_profile_id)
            } else {
                None
            };
            let list = silo::profiles_list(app.clone(), ctx().state(), id.clone()).await;
            // The profile used last, without a PIN: no picker in between; the list shows only if selecting fails.
            let again = list
                .as_ref()
                .ok()
                .and_then(|p| p.iter().find(|x| Some(&x.id) == last.as_ref()).cloned());
            let selected = match &again {
                Some(p) if !p.has_pin => {
                    Some(silo::profiles_select(app, ctx().state(), id.clone(), p.id.clone(), None).await)
                }
                _ => None,
            };
            (id, origin, list, again, selected)
        },
        |w, (id, origin, list, again, selected)| {
            match selected {
                Some(Ok(())) => {
                    super::shell::enter(&id);
                    navigate_reset(Route::Home);
                    return;
                }
                Some(Err(e)) if needs_sign_in(&e) => {
                    navigate_reset(Route::Login {
                        server: id,
                        revoked: true,
                    });
                    return;
                }
                Some(Err(e)) => set_error(w, Some(&e)),
                None => {}
            }
            let c = w.global::<Connect>();
            c.set_login_server(shown(&origin).into());
            c.set_profiles_loading(false);
            match list {
                Ok(p) => {
                    let rows: Vec<ProfileRow> = p
                        .iter()
                        .map(|x| ProfileRow {
                            id: x.id.clone().into(),
                            name: x.name.clone().into(),
                            initial: initial(&x.name).into(),
                            kids: x.is_child,
                            locked: x.has_pin,
                        })
                        .collect();
                    c.set_profile_tags(rows.iter().any(|r| r.kids || r.locked));
                    c.set_profiles(ModelRc::new(VecModel::from(rows)));
                    // A locked profile used last only needs its PIN.
                    if let Some(a) = again.filter(|a| a.has_pin) {
                        c.set_pin_for(a.id.into());
                        c.set_pin_name(a.name.into());
                    }
                    crate::commands::app_ready();
                }
                Err(e) if needs_sign_in(&e) => navigate_reset(Route::Login {
                    server: id,
                    revoked: true,
                }),
                Err(e) => {
                    set_error(w, Some(&e));
                    crate::commands::app_ready();
                }
            }
        },
    );
}

fn choose(profile: String, pin: Option<String>) {
    let server = ctx().server();
    let app = ctx().app.clone();
    // At once, not on the next turn: a double click must not choose twice.
    if let Some(w) = ctx().win.upgrade() {
        let c = w.global::<Connect>();
        if c.get_profile_busy() {
            return;
        }
        c.set_profile_busy(true);
    }
    spawn_page(
        silo::profiles_select(app, ctx().state(), server.clone(), profile, pin),
        move |w, r| match r {
            Ok(()) => {
                super::shell::enter(&server);
                navigate_reset(Route::Home);
            }
            Err(e) if needs_sign_in(&e) => navigate_reset(Route::Login { server, revoked: true }),
            Err(e) => {
                w.global::<Connect>().set_profile_busy(false);
                set_error(w, Some(&e));
            }
        },
    );
}

/// Cancelled while the server was still answering: the list it went back to shows the outcome.
fn after_cancel(page: u64) {
    crate::app::on_ui(move |_| {
        if ctx().page_gen() != page && crate::app::current() == Some(Route::Servers) {
            crate::app::reload();
        }
    });
}

pub fn wire(w: &AppWindow) {
    let c = w.global::<Connect>();
    c.on_open(|s| {
        let id = s.id.to_string();
        ctx().set_server(&id);
        if s.signed_in {
            // The server opened last is the one the next start returns to.
            let a = id.clone();
            spawn(silo::servers_activate(ctx().state(), a), |_, _| {});
            navigate(Route::Profiles { server: id, auto: true });
        } else {
            navigate(Route::Login {
                server: id,
                revoked: false,
            });
        }
    });
    c.on_sign_out(|s| {
        spawn_page(silo::auth_logout(ctx().state(), s.id.to_string()), |w, r| {
            load_servers(w);
            if let Err(e) = r {
                set_error(w, Some(&e));
            }
        });
    });
    c.on_remove(|s| {
        spawn_page(silo::servers_remove(ctx().state(), s.id.to_string()), |w, r| {
            load_servers(w);
            if let Err(e) = r {
                set_error(w, Some(&e));
            }
        });
    });
    c.on_add(|| navigate(Route::AddServer));
    c.on_settings(|| navigate(Route::Settings));
    c.on_about(|| navigate(Route::About));
    c.on_cancel(|| navigate_reset(Route::Servers));
    c.on_retry_profiles(crate::app::reload);
    c.on_back_to_servers(|| navigate_reset(Route::Servers));

    c.on_check(|url| {
        static CHECKS: AtomicU64 = AtomicU64::new(0);
        let mine = CHECKS.fetch_add(1, Ordering::SeqCst) + 1;
        crate::app::on_ui(|w| {
            let c = w.global::<Connect>();
            c.set_probing(true);
            c.set_probed(false);
            set_error(w, None);
        });
        spawn_page(silo::servers_probe(ctx().state(), url.to_string()), move |w, r| {
            let c = w.global::<Connect>();
            // Edited while it was checked: the answer belongs to another address, which may have its own check running.
            if c.get_url() != url || mine != CHECKS.load(Ordering::SeqCst) {
                return;
            }
            c.set_probing(false);
            match r {
                Ok(p) => {
                    c.set_probed(true);
                    c.set_url(p.origin.clone().into());
                    c.set_probe_version(format!("Silo {} · API {}", p.server_version, p.api_major).into());
                    c.set_probe_insecure(p.insecure);
                    c.set_probe_untested(p.untested);
                    c.set_probe_reported_origin(p.reported_origin.unwrap_or_default().into());
                    c.set_probe_known(p.known);
                }
                Err(e) => set_error(w, Some(&e)),
            }
        });
    });
    c.on_confirm_add(move || {
        let weak = ctx().win.clone();
        let Some(w) = weak.upgrade() else { return };
        let origin = w.global::<Connect>().get_url().to_string();
        w.global::<Connect>().set_adding(true);
        let page = ctx().page_gen();
        let added = async move {
            let r = silo::servers_add(ctx().state(), origin).await;
            after_cancel(page);
            r
        };
        spawn_page(added, |w, r| {
            w.global::<Connect>().set_adding(false);
            match r {
                Ok(s) => {
                    ctx().set_server(&s.server_id);
                    navigate_replace(Route::Login {
                        server: s.server_id,
                        revoked: false,
                    });
                }
                Err(e) => set_error(w, Some(&e)),
            }
        });
    });

    c.on_sign_in(|user, pass| {
        let server = ctx().server();
        // At once, not on the next turn: a double click must not sign in twice.
        if let Some(w) = ctx().win.upgrade() {
            let c = w.global::<Connect>();
            c.set_login_busy(true);
            c.set_password_change(false);
            set_error(&w, None);
        }
        let (user, pass) = (user.to_string(), pass.to_string());
        let page = ctx().page_gen();
        spawn_page(
            async move {
                let r = silo::auth_login(ctx().state(), server.clone(), user, pass).await;
                // The server only allows a password change in this state; nuaro has no such screen.
                if let Ok(v) = &r
                    && v.password_change_required
                {
                    let _ = silo::auth_logout(ctx().state(), server.clone()).await;
                }
                after_cancel(page);
                (server, r)
            },
            |w, (server, r)| {
                let c = w.global::<Connect>();
                c.set_login_busy(false);
                match r {
                    Ok(v) if v.password_change_required => c.set_password_change(true),
                    Ok(_) => {
                        c.set_username("".into());
                        navigate_replace(Route::Profiles { server, auto: false });
                    }
                    Err(e) => set_error(w, Some(&e)),
                }
            },
        );
    });

    c.on_pick(|p| {
        let w = ctx().win.upgrade();
        if let Some(w) = w {
            set_error(&w, None);
            let c = w.global::<Connect>();
            if p.locked {
                c.set_pin_for(p.id.clone());
                c.set_pin_name(p.name.clone());
                return;
            }
        }
        choose(p.id.to_string(), None);
    });
    c.on_unlock(|pin| {
        let Some(w) = ctx().win.upgrade() else { return };
        let id = w.global::<Connect>().get_pin_for().to_string();
        if !id.is_empty() {
            choose(id, Some(pin.to_string()));
        }
    });
}
