//! The small part of Tauri's API the host modules were written against (ADR-0017): app-wide state, events to the UI,
//! the async runtime and a few main-window calls. Keeping these names lets the host logic carry over unchanged from
//! the WebView2 app; the Slint UI is the only new consumer.
use serde::Serialize;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock, RwLock};

/// Marker kept so `fn f<R: Runtime>(app: &AppHandle<R>)` signatures still compile.
pub trait Runtime: Send + Sync + 'static {}
#[derive(Debug, Clone, Copy, Default)]
pub struct Wry;
impl Runtime for Wry {}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

type Listener = Box<dyn Fn(&str, serde_json::Value) + Send + Sync>;

struct Inner {
    states: RwLock<HashMap<TypeId, &'static (dyn Any + Send + Sync)>>,
    listener: OnceLock<Listener>,
    version: String,
}

/// Handle to the app's shared state. Cheap to clone; every clone sees the same state.
pub struct AppHandle<R: Runtime = Wry>(Arc<Inner>, PhantomData<R>);

impl<R: Runtime> Clone for AppHandle<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl AppHandle {
    /// `tauri::App::handle`: the setup code took the app and asked it for its handle.
    pub fn handle(&self) -> &Self {
        self
    }

    pub fn new(version: String) -> Self {
        Self(
            Arc::new(Inner {
                states: RwLock::new(HashMap::new()),
                listener: OnceLock::new(),
                version,
            }),
            PhantomData,
        )
    }

    /// Where host events go (the UI dispatcher); set once at startup.
    pub fn set_listener(&self, f: impl Fn(&str, serde_json::Value) + Send + Sync + 'static) {
        let _ = self.0.listener.set(Box::new(f));
    }

    pub fn version(&self) -> &str {
        &self.0.version
    }
}

/// `tauri::State`: a borrowed piece of managed state.
pub struct State<'a, T: 'static>(pub &'a T);

impl<T> State<'_, T> {
    pub fn inner(&self) -> &T {
        self.0
    }
}

impl<T> std::ops::Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}

impl<T> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for State<'_, T> {}

pub trait Manager<R: Runtime> {
    fn handle_ref(&self) -> &AppHandle<R>;

    /// Managed state lives for the whole process (leaked once at startup, as Tauri keeps it until exit).
    fn manage<T: Send + Sync + 'static>(&self, value: T) -> bool {
        let mut map = self.handle_ref().0.states.write().unwrap_or_else(|e| e.into_inner());
        if map.contains_key(&TypeId::of::<T>()) {
            return false;
        }
        let leaked: &'static T = Box::leak(Box::new(value));
        map.insert(TypeId::of::<T>(), leaked);
        true
    }

    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'static, T>> {
        let map = self.handle_ref().0.states.read().unwrap_or_else(|e| e.into_inner());
        let any: &'static (dyn Any + Send + Sync) = *map.get(&TypeId::of::<T>())?;
        any.downcast_ref::<T>().map(State)
    }

    /// Panics when the state was never managed: a startup bug, as in Tauri.
    fn state<T: Send + Sync + 'static>(&self) -> State<'static, T> {
        match self.try_state::<T>() {
            Some(s) => s,
            // Same contract as tauri::Manager::state: every type is managed in `app::setup` before any use.
            None => panic!("state {} not managed", std::any::type_name::<T>()),
        }
    }

    fn app_handle(&self) -> &AppHandle<R> {
        self.handle_ref()
    }

    fn get_webview_window(&self, label: &str) -> Option<Window> {
        (label == "main").then(Window::main).flatten()
    }
}

impl<R: Runtime> Manager<R> for AppHandle<R> {
    fn handle_ref(&self) -> &AppHandle<R> {
        self
    }
}

pub trait Emitter {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), Error>;
}

impl<R: Runtime> Emitter for AppHandle<R> {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), Error> {
        let value = serde_json::to_value(payload).map_err(|e| Error(e.to_string()))?;
        if let Some(f) = self.0.listener.get() {
            f(event, value);
        }
        Ok(())
    }
}

impl<R: Runtime> AppHandle<R> {
    /// Run on the UI (Slint event loop) thread.
    pub fn run_on_main_thread(&self, f: impl FnOnce() + Send + 'static) -> Result<(), Error> {
        slint::invoke_from_event_loop(f).map_err(|e| Error(e.to_string()))
    }
}

pub mod async_runtime {
    use std::future::Future;
    use std::sync::OnceLock;

    pub use tokio::task::JoinHandle;

    fn rt() -> &'static tokio::runtime::Runtime {
        static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
        RT.get_or_init(|| {
            // Without a runtime nothing in the app can work; failing here is a broken system, not a recoverable state.
            #[allow(clippy::expect_used)]
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("granary-rt")
                .build()
                .expect("tokio runtime")
        })
    }

    pub fn handle() -> tokio::runtime::Handle {
        rt().handle().clone()
    }

    pub fn spawn<F>(f: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        rt().spawn(f)
    }

    pub fn spawn_blocking<F, T>(f: F) -> JoinHandle<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        rt().spawn_blocking(f)
    }

    pub fn block_on<F: Future>(f: F) -> F::Output {
        rt().block_on(f)
    }
}

pub mod ipc {
    /// Raw bytes for the UI (Tauri sent these as an ArrayBuffer).
    pub struct Response(pub Vec<u8>);
    impl Response {
        pub fn new(bytes: Vec<u8>) -> Self {
            Self(bytes)
        }
    }
}

/// Just enough of `http` for the artwork handler, which now returns its bytes to the UI instead of the WebView.
pub mod http {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct StatusCode(pub u16);
    impl StatusCode {
        pub const OK: Self = Self(200);
        pub const NOT_FOUND: Self = Self(404);
    }

    pub mod header {
        pub const CONTENT_TYPE: &str = "content-type";
        pub const CACHE_CONTROL: &str = "cache-control";
    }

    pub struct Response<T> {
        pub status: StatusCode,
        pub content_type: Option<String>,
        pub body: T,
    }

    impl<T: Default> Response<T> {
        pub fn new(body: T) -> Self {
            Self {
                status: StatusCode::OK,
                content_type: None,
                body,
            }
        }
        pub fn builder() -> Builder {
            Builder {
                status: StatusCode::OK,
                content_type: None,
            }
        }
        pub fn status(&self) -> StatusCode {
            self.status
        }
        pub fn body(&self) -> &T {
            &self.body
        }
    }

    pub struct Builder {
        status: StatusCode,
        content_type: Option<String>,
    }

    impl Builder {
        pub fn status(mut self, s: StatusCode) -> Self {
            self.status = s;
            self
        }
        pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
            if k.eq_ignore_ascii_case(header::CONTENT_TYPE) {
                self.content_type = Some(v.into());
            }
            self
        }
        pub fn body<T>(self, body: T) -> Result<Response<T>, std::convert::Infallible> {
            Ok(Response {
                status: self.status,
                content_type: self.content_type,
                body,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalPosition<T> {
    pub x: T,
    pub y: T,
}
impl<T> PhysicalPosition<T> {
    pub fn new(x: T, y: T) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalSize<T> {
    pub width: T,
    pub height: T,
}
impl<T> PhysicalSize<T> {
    pub fn new(width: T, height: T) -> Self {
        Self { width, height }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalSize<T> {
    pub width: T,
    pub height: T,
}

#[derive(Debug, Clone, Copy)]
pub enum Size {
    Physical(PhysicalSize<u32>),
    Logical(LogicalSize<f64>),
}
impl From<PhysicalSize<u32>> for Size {
    fn from(s: PhysicalSize<u32>) -> Self {
        Self::Physical(s)
    }
}
impl From<LogicalSize<f64>> for Size {
    fn from(s: LogicalSize<f64>) -> Self {
        Self::Logical(s)
    }
}

pub use crate::window::Window;

/// `tauri::App` during setup: here the same as the handle.
pub type App = AppHandle;
