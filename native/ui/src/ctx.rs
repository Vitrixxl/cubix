//! What every page reads and changes: the store, the account's synchronisation, the window's shape and the toast.
use qbix_core::api::Api;
use qbix_core::store::Store;
use qbix_core::training::Stats;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum SyncState {
    /// A guest: everything stays on this device.
    Local,
    Syncing,
    Synced,
    /// Waiting for the network; the changes stay here until then.
    Offline,
    /// The session ended: sign in again.
    SignIn,
    Error(String),
}

/// What figures are worked out of, and the language they are told in: the same as long as none of it changed.
type State = ([u64; 7], &'static str);

/// What a view works out from the store (averages over thousands of solves), kept from one frame to the next until the
/// store changes or `key` does (the event, the order shown). Views draw from `&self`, hence the cell. The settings are
/// not looked at: what is read of them goes in the key.
pub struct Memo<K, V>(RefCell<Option<(State, K, Rc<V>)>>);

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self { Self(Default::default()) }
}

impl<K: PartialEq, V> Memo<K, V> {
    pub fn get(&self, ctx: &Ctx, key: K, work: impl FnOnce() -> V) -> Rc<V> {
        let mut kept = self.0.borrow_mut();
        let state = ctx.state();
        match &*kept {
            Some((s, k, v)) if *s == state && *k == key => v.clone(),
            _ => {
                let v = Rc::new(work());
                *kept = Some((state, key, v.clone()));
                v
            }
        }
    }
}

/// The same, for what takes longer than a frame after years of solves: worked out on a thread of its own, from a copy of
/// the store. Until it is there the one before it answers, and none before the first.
pub struct Ahead<K, V> {
    kept: RefCell<Option<(State, K, Arc<V>)>>,
    coming: RefCell<Option<(State, K, Receiver<V>)>>,
}

impl<K, V> Default for Ahead<K, V> {
    fn default() -> Self { Self { kept: Default::default(), coming: Default::default() } }
}

impl<K: PartialEq, V: Send + Sync + 'static> Ahead<K, V> {
    fn is(&self, ctx: &Ctx, key: &K) -> bool { self.kept.borrow().as_ref().is_some_and(|(s, k, _)| *s == ctx.state() && k == key) }

    /// Has it worked out, before it is shown: nothing waits for it.
    pub fn ask(&self, ctx: &Ctx, key: K, work: impl FnOnce(&Store) -> V + Send + 'static) {
        if self.coming.borrow().is_some() || self.is(ctx, &key) { return }
        let (tx, rx) = channel();
        let (store, wake) = (ctx.store.clone(), ctx.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(&store));
            if let Some(w) = wake.get() { w.request_repaint() }
        });
        *self.coming.borrow_mut() = Some((ctx.state(), key, rx));
    }

    fn arrive(&self, wait: Duration) {
        let mut coming = self.coming.borrow_mut();
        let Some((state, key, rx)) = coming.take() else { return };
        match rx.recv_timeout(wait) {
            Ok(v) => *self.kept.borrow_mut() = Some((state, key, Arc::new(v))),
            Err(RecvTimeoutError::Timeout) => *coming = Some((state, key, rx)),
            Err(RecvTimeoutError::Disconnected) => {}
        }
    }

    pub fn get(&self, ctx: &Ctx, key: K, work: impl FnOnce(&Store) -> V + Send + 'static) -> Option<Arc<V>> {
        self.arrive(Duration::ZERO);
        if !self.is(ctx, &key) {
            self.ask(ctx, key, work);
            // Most often it takes less than a frame can spare: it is there at once.
            self.arrive(Duration::from_millis(2));
        }
        self.kept.borrow().as_ref().map(|k| k.2.clone())
    }
}

/// What the toast's button does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToastAction {
    UndoDelete,
    /// Downloads the build the server offers, unless it is here already, and hands it to the system's installer.
    Update,
}

/// A newer build than this one, which the server offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Update {
    pub build: u64,
    /// How much of it is on the phone, in hundredths: 100 once it only has to be installed, None when it is not here.
    pub here: Option<u8>,
}

impl Update {
    /// How far its download is, while it lasts.
    pub fn coming(&self) -> Option<u8> { self.here.filter(|p| *p < 100) }

    /// What its button does.
    pub fn action(&self) -> &'static str { if self.here.is_none() { "Update" } else if crate::system::restarts() { "Restart Qbix" } else { "Install" } }

    /// What is told of it.
    pub fn told(&self) -> &'static str { if self.here == Some(100) && crate::system::restarts() { "The new version is ready" } else { "A new version is available" } }
}

/// How the search for a newer build stands, when it is asked for from the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Search {
    #[default]
    Idle,
    Asking,
    /// This one is the newest.
    Newest,
    /// The site did not answer.
    Lost,
    /// There is one, which could not come.
    Failed,
}

/// The smart cube: what the radio sees and, once one is connected, its state as it turns.
#[derive(Default)]
pub struct Smart {
    pub found: Vec<(String, String)>,
    pub scanning: bool,
    pub connecting: Option<String>,
    pub name: Option<String>,
    pub battery: Option<u8>,
    /// The cube as it stands, white on top and green in front (as the cube reports it).
    pub cube: Option<qbix_core::cube::Cube>,
    /// Its turns, with when they were made (ms since 1970).
    pub turns: Vec<(String, i64)>,
    pub need_mac: Option<(String, Option<String>)>,
    pub error: Option<String>,
    /// Bumped at each change, for the drawings that follow it.
    pub revision: u64,
}

pub struct Ctx {
    pub store: Store,
    pub sync: SyncState,
    /// A phone's layout: the tab bar, sheets from the bottom.
    pub phone: bool,
    pub width: f32,
    pub height: f32,
    /// How much of it the system's bar covers at the bottom.
    pub foot: f32,
    pub toast: Option<(String, Option<ToastAction>)>,
    /// The newer build the server offers, if it does.
    pub update: Option<Update>,
    pub search: Search,
    /// Whether this app has newer builds to look for (`system::looks`).
    pub served: bool,
    /// The account's changes should come down now (a sign-in).
    pub pull: bool,
    /// The app's socket, once connected (messages sent while it is down are dropped).
    pub live: Option<qbix_core::live::Sender>,
    /// The socket is up, and says what changes: the beat has nothing to ask.
    pub online: bool,
    pub ble: Option<crate::ble::Handle>,
    pub smart: Smart,
    /// Every trained case's figures (`stats`), and the first ones, worked out as the app starts.
    stats: RefCell<Arc<Stats>>,
    first: Arc<OnceLock<Stats>>,
    /// The window, for the threads that have something new for it.
    pub wake: Arc<OnceLock<egui::Context>>,
}

impl Ctx {
    pub fn new(mut store: Store) -> Self {
        qbix_core::sync::retry(&mut store);
        let sync = if store.signed_in() { SyncState::Offline } else { SyncState::Local };
        let first = Arc::new(OnceLock::new());
        let (copy, ready) = (store.clone(), first.clone());
        std::thread::spawn(move || {
            let mut stats = Stats::default();
            stats.refresh(&copy);
            let _ = ready.set(stats);
        });
        Self { store, sync, phone: false, width: 1440.0, height: 900.0, foot: 0.0, toast: None, update: None, search: Search::Idle, served: crate::system::looks() || std::env::var_os("QBIX_UPDATE").is_some(), pull: false, live: None, online: false, ble: None, smart: Smart::default(), stats: Default::default(), first, wake: Default::default() }
    }

    /// The store changed: it is written now (on its own thread, which says what it cannot write), and goes up at the next
    /// synchronisation.
    pub fn changed(&mut self) { self.store.save() }

    fn state(&self) -> State { (self.store.state(), qbix_core::i18n::language()) }

    /// Every trained case's figures, as they stand.
    pub fn stats(&self) -> Arc<Stats> {
        let mut stats = self.stats.borrow_mut();
        if !stats.fresh(&self.store) {
            if stats.is_empty() && let Some(first) = self.first.get() { *stats = Arc::new(first.clone()) }
            Arc::make_mut(&mut stats).refresh(&self.store);
        }
        stats.clone()
    }

    pub fn api(&self) -> Api { Api { live: self.live.clone(), ..Api::new(&self.store.settings.server, self.store.token.clone()) } }

    pub fn toast(&mut self, text: String) { self.toast = Some((text, None)) }

    pub fn toast_with(&mut self, text: String, action: ToastAction) { self.toast = Some((text, Some(action))) }

    pub fn username(&self) -> String { self.store.user.as_ref().filter(|u| !u.is_guest).map_or_else(|| qbix_core::t("Guest"), |u| u.username.clone()) }
}

/// Runs a blocking call (the network, a long computation) away from the interface.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> crate::task::Work<T> { Box::new(work) }
