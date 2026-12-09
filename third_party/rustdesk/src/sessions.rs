//! Session registry shared by every UI layer.
//!
//! This module used to live inside `src/flutter.rs` as `pub mod sessions`. It was a *child*
//! module there, so it could reach `FlutterHandler`'s private fields directly. Once the
//! registry has to serve a second frontend (the Tauri embed layer) it can no longer hard-code
//! `FlutterHandler`, so the handler-specific bits are behind two small traits:
//!
//! * [`SessionUiHandler`] — implemented by the whole UI handler (`FlutterHandler`,
//!   `TauriHandler`). Exposes the per-UI-session map plus the few side effects the registry
//!   needs (peer version, "close connection" notification).
//! * [`UiSessionState`] — implemented by the per-window state value (`SessionHandler`, …).
//!   Exposes which displays a window shows and which displays it still renders.
//!
//! A build enables exactly one frontend, so [`UiHandler`] is a concrete alias, not a generic
//! parameter: the registry stays a plain `lazy_static` instead of a generic singleton.
//!
//! Upstream note: this file is a fork-only addition. When rebasing onto a newer RustDesk,
//! diff this file against `flutter.rs`'s old `pub mod sessions { ... }` block.

use crate::client::Interface;
use crate::ui_session_interface::{InvokeUiSession, Session};
use base::config::keys;
use hbb_common::{config::LocalConfig, rendezvous_proto::ConnType, SessionID};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

/// The frontend handler active in this build.
#[cfg(feature = "flutter")]
pub type UiHandler = crate::flutter::FlutterHandler;
#[cfg(all(feature = "tauri-embed", not(feature = "flutter")))]
pub type UiHandler = crate::tauri_embed::TauriHandler;

/// A reference to one peer session driven by the active [`UiHandler`].
pub type SessionRef = Arc<Session<UiHandler>>;

/// Per-window state kept next to each `SessionID` in [`SessionUiHandler::ui_sessions`].
pub trait UiSessionState: Default + Send + Sync + 'static {
    /// Displays this window currently shows.
    fn displays(&self) -> Vec<usize>;
    /// Replace the display list for this window.
    fn set_displays(&mut self, displays: Vec<usize>);
    /// Displays this window still has a live renderer for.
    fn rendered_displays(&self) -> Vec<usize>;
    /// Tell the window whether the peer supports multiple UI sessions.
    fn set_support_multi_ui_session(&mut self, supported: bool);
}

/// The whole-UI-handler side of the registry's needs.
pub trait SessionUiHandler: InvokeUiSession {
    type UiSession: UiSessionState;

    /// `SessionID -> per-window state` for this peer session.
    fn ui_sessions(&self) -> &Arc<RwLock<HashMap<SessionID, Self::UiSession>>>;

    /// Peer version string (used to decide multi-UI-session support).
    fn peer_version(&self) -> String;

    /// Notify the UI that another connection to the same peer was closed.
    fn notify_close_connection(&self);

    /// Tear down the event stream of one UI session (mobile-only path).
    fn close_event_stream(&self, session_id: SessionID);

    /// Push a UI event to every window of this peer session, except `excludes`.
    fn push_event<V>(&self, name: &str, event: &[(&str, V)], excludes: &[&SessionID])
    where
        V: Sized + serde::Serialize + Clone;

    /// Push a UI event only to the windows in `include`.
    fn push_event_to<V>(&self, name: &str, event: &[(&str, V)], include: &[&SessionID])
    where
        V: Sized + serde::Serialize + Clone;
}

lazy_static::lazy_static! {
    /// peer -> peer session, peer session -> ui sessions
    static ref SESSIONS: RwLock<HashMap<(String, ConnType), SessionRef>> = Default::default();
    /// The UI window that currently owns keyboard focus (desktop only).
    pub(crate) static ref CUR_SESSION_ID: RwLock<SessionID> = Default::default();
}

/// The session the keyboard grab loop routes events to.
#[inline]
pub fn get_cur_session_id() -> SessionID {
    CUR_SESSION_ID.read().unwrap().clone()
}

#[inline]
pub fn set_cur_session_id(session_id: SessionID) {
    let mut current = CUR_SESSION_ID.write().unwrap();
    if *current != session_id {
        #[cfg(feature = "flutter")]
        crate::keyboard::shortcuts::transfer_released_modifiers(&current, &session_id);
        *current = session_id;
    }
}

#[inline]
pub fn get_cur_session() -> Option<SessionRef> {
    get_session_by_session_id(&get_cur_session_id())
}

#[inline]
pub fn get_cur_peer_id() -> String {
    get_peer_id_by_session_id(&get_cur_session_id(), ConnType::DEFAULT_CONN).unwrap_or_default()
}

/// Deliver a UI event to the session identified by `session_id`.
#[inline]
pub fn push_session_event(session_id: &SessionID, name: &str, event: Vec<(&str, &str)>) {
    if let Some(s) = get_session_by_session_id(session_id) {
        s.ui_handler.push_event(name, &event, &[]);
    }
}

#[inline]
pub fn get_session_count(peer_id: String, conn_type: ConnType) -> usize {
    SESSIONS
        .read()
        .unwrap()
        .get(&(peer_id, conn_type))
        .map(|s| s.ui_handler.ui_sessions().read().unwrap().len())
        .unwrap_or(0)
}

#[inline]
pub fn get_peer_id_by_session_id(id: &SessionID, conn_type: ConnType) -> Option<String> {
    SESSIONS
        .read()
        .unwrap()
        .iter()
        .find_map(|((peer_id, t), s)| {
            if *t == conn_type && s.ui_handler.ui_sessions().read().unwrap().contains_key(id) {
                Some(peer_id.clone())
            } else {
                None
            }
        })
}

#[inline]
pub fn get_session_by_session_id(id: &SessionID) -> Option<SessionRef> {
    SESSIONS
        .read()
        .unwrap()
        .values()
        .find(|s| s.ui_handler.ui_sessions().read().unwrap().contains_key(id))
        .cloned()
}

#[inline]
pub fn get_session_by_peer_id(peer_id: String, conn_type: ConnType) -> Option<SessionRef> {
    SESSIONS.read().unwrap().get(&(peer_id, conn_type)).cloned()
}

pub fn close_other_connections_on_remote_desktop_window_close(desktop: &SessionRef) {
    if !LocalConfig::get_bool_option(
        keys::OPTION_ALLOW_CLOSE_OTHER_CONNECTIONS_ON_REMOTE_DESKTOP_WINDOW_CLOSE,
    ) || !desktop.is_default()
    {
        return;
    }
    let peer_id = desktop.get_id();
    let sessions: Vec<_> = SESSIONS
        .read()
        .unwrap()
        .iter()
        .filter(|((id, conn_type), _)| id == &peer_id && *conn_type != ConnType::DEFAULT_CONN)
        .map(|(_, session)| session.clone())
        .collect();
    for session in sessions {
        session.close();
        session.ui_handler.notify_close_connection();
    }
}

#[inline]
pub fn remove_session_by_session_id(id: &SessionID) -> Option<SessionRef> {
    let mut remove_peer_key = None;
    for (peer_key, s) in SESSIONS.write().unwrap().iter_mut() {
        let mut write_lock = s.ui_handler.ui_sessions().write().unwrap();
        let remove_ret = write_lock.remove(id);
        match remove_ret {
            Some(_) => {
                if write_lock.is_empty() {
                    remove_peer_key = Some(peer_key.clone());
                } else {
                    check_remove_unused_displays(None, id, s, &write_lock);
                }
                break;
            }
            None => {}
        }
    }
    let s = SESSIONS.write().unwrap().remove(&remove_peer_key?);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    update_session_count_to_server();
    s
}

/// Close every client session, returning how many peer sessions were closed.
///
/// Used when the UI is gone but the process keeps running, e.g. the Android
/// task is swiped away from recents while a foreground service keeps the
/// process alive. The orphaned `io_loop` would otherwise keep answering
/// `TestDelay`, so the peer never hits its inactivity timeout and the
/// session stays established with no way to close it.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn close_all_sessions() -> usize {
    // Release held keys before draining: the release path sends through
    // `get_cur_session()`, which resolves against SESSIONS, so draining
    // first would take TO_RELEASE and then silently drop every key-up,
    // leaving the key stuck on the controlled side. A no-op when nothing
    // is held.
    crate::keyboard::release_remote_keys("map");
    // Drain so the map lock is released before closing each session.
    let sessions: Vec<SessionRef> = SESSIONS
        .write()
        .unwrap()
        .drain()
        .map(|(_, session)| session)
        .collect();
    for session in sessions.iter() {
        let session_ids: Vec<SessionID> = session
            .ui_handler
            .ui_sessions()
            .read()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        for session_id in session_ids {
            session.close_event_stream(session_id);
        }
        session.close();
    }
    sessions.len()
}

/// Check if removing a session by session_id would result in removing the entire peer.
///
/// Returns:
/// - `true`: The session exists and removing it would leave the peer with no other sessions,
///           so the entire peer would be removed (equivalent to `remove_session_by_session_id` returning `Some`)
/// - `false`: The session doesn't exist, or it exists but the peer has other sessions,
///            so the peer would not be removed (equivalent to `remove_session_by_session_id` returning `None`)
#[inline]
pub fn would_remove_peer_by_session_id(id: &SessionID) -> bool {
    for (_peer_key, s) in SESSIONS.read().unwrap().iter() {
        let read_lock = s.ui_handler.ui_sessions().read().unwrap();
        if read_lock.contains_key(id) {
            // Found the session, check if it's the only one for this peer
            return read_lock.len() == 1;
        }
    }
    // Session not found
    false
}

fn check_remove_unused_displays(
    current: Option<usize>,
    session_id: &SessionID,
    session: &SessionRef,
    handlers: &HashMap<SessionID, <UiHandler as SessionUiHandler>::UiSession>,
) {
    // Set capture displays if some are not used any more.
    let mut remains_displays = HashSet::new();
    if let Some(current) = current {
        remains_displays.insert(current);
    }
    for (k, h) in handlers.iter() {
        if k == session_id {
            continue;
        }
        remains_displays.extend(h.rendered_displays());
    }
    if !remains_displays.is_empty() {
        session.capture_displays(
            vec![],
            vec![],
            remains_displays.iter().map(|d| *d as i32).collect(),
        );
    }
}

pub fn session_switch_display(is_desktop: bool, session_id: SessionID, value: Vec<i32>) {
    for s in SESSIONS.read().unwrap().values() {
        let mut write_lock = s.ui_handler.ui_sessions().write().unwrap();
        if let Some(h) = write_lock.get_mut(&session_id) {
            h.set_displays(value.iter().map(|x| *x as usize).collect::<_>());
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let displays_refresh = value.clone();
            if value.len() == 1 {
                // Switch display.
                // This operation will also cause the peer to send a switch display message.
                // The switch display message will contain `SupportedResolutions`, which is useful when changing resolutions.
                s.switch_display(value[0]);
                // Reset the valid flag of the display.
                s.next_rgba(value[0] as usize);

                if !is_desktop {
                    s.capture_displays(vec![], vec![], value);
                } else {
                    // Check if other displays are needed.
                    if value.len() == 1 {
                        check_remove_unused_displays(
                            Some(value[0] as _),
                            &session_id,
                            &s,
                            &write_lock,
                        );
                    }
                }
            } else {
                // Try capture all displays.
                s.capture_displays(vec![], vec![], value);
            }
            // When switching display, we also need to send "Refresh display" message.
            // On the controlled side:
            // 1. If this display is not currently captured -> Refresh -> Message "Refresh display" is not required.
            // One more key frame (first frame) will be sent because the refresh message.
            // 2. If this display is currently captured -> Not refresh -> Message "Refresh display" is required.
            // Without the message, the control side cannot see the latest display image.
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let is_support_multi_ui_session =
                    crate::common::is_support_multi_ui_session(&s.ui_handler.peer_version());
                if is_support_multi_ui_session {
                    for display in displays_refresh.iter() {
                        s.refresh_video(*display);
                    }
                }
            }
            break;
        }
    }
}

#[inline]
pub fn insert_session(session_id: SessionID, conn_type: ConnType, session: SessionRef) {
    SESSIONS
        .write()
        .unwrap()
        .entry((session.get_id(), conn_type))
        .or_insert(session)
        .ui_handler
        .ui_sessions()
        .write()
        .unwrap()
        .insert(session_id, Default::default());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    update_session_count_to_server();
}

#[inline]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn update_session_count_to_server() {
    crate::ipc::update_controlling_session_count(SESSIONS.read().unwrap().len()).ok();
}

#[inline]
pub fn insert_peer_session_id(
    peer_id: String,
    conn_type: ConnType,
    session_id: SessionID,
    displays: Vec<i32>,
) -> bool {
    if let Some(s) = SESSIONS.read().unwrap().get(&(peer_id, conn_type)) {
        let mut h = <<UiHandler as SessionUiHandler>::UiSession as Default>::default();
        h.set_displays(displays.iter().map(|x| *x as usize).collect::<_>());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let is_support_multi_ui_session =
            crate::common::is_support_multi_ui_session(&s.ui_handler.peer_version());
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let is_support_multi_ui_session = false;
        h.set_support_multi_ui_session(is_support_multi_ui_session);
        let _ = s
            .ui_handler
            .ui_sessions()
            .write()
            .unwrap()
            .insert(session_id, h);
        // If the session is a single display session, it may be a software rgba rendered display.
        // If this is the second time the display is opened, the old valid flag may be true.
        if displays.len() == 1 {
            s.ui_handler.next_rgba(displays[0] as usize);
        }
        true
    } else {
        false
    }
}

#[inline]
pub fn get_sessions() -> Vec<SessionRef> {
    SESSIONS.read().unwrap().values().cloned().collect()
}

#[inline]
#[cfg(not(target_os = "ios"))]
pub fn has_sessions_running(conn_type: ConnType) -> bool {
    SESSIONS.read().unwrap().iter().any(|((_, r#type), s)| {
        *r#type == conn_type && !s.ui_handler.ui_sessions().read().unwrap().is_empty()
    })
}

#[inline]
#[cfg(not(target_os = "ios"))]
pub fn has_connected_sessions_running(conn_type: ConnType) -> bool {
    SESSIONS.read().unwrap().iter().any(|((_, r#type), s)| {
        *r#type == conn_type
            && !s.ui_handler.ui_sessions().read().unwrap().is_empty()
            && s.connection_round_state.lock().unwrap().is_connected()
    })
}
