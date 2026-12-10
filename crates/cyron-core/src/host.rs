//! The services the backend needs from whatever window hosts it.
//!
//! Commands only ever asked their host for two things: where Cyron keeps its
//! data, and a way to report progress while a long job runs. `Host` provides
//! exactly that, so the same commands serve the native window, the tests and
//! the stdio MCP server without depending on any UI framework.

use std::any::Any;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Folder name under `%APPDATA%`. It matches the identifier earlier releases
/// used, so history, quarantine and the search index carry over unchanged.
pub const APP_IDENTIFIER: &str = "dev.cyron.uninstaller";

/// A progress event: the channel name a command emits on and its typed payload.
/// Receivers downcast the payload to the type the command documents.
pub struct HostEvent {
    pub name: String,
    pub payload: Box<dyn Any + Send>,
}

type EventSink = Arc<dyn Fn(HostEvent) + Send + Sync>;

struct HostInner {
    data_dir: Option<PathBuf>,
    sink: RwLock<Option<EventSink>>,
}

/// Cheap to clone; every clone shares one data folder and one event sink.
#[derive(Clone)]
pub struct Host {
    inner: Arc<HostInner>,
}

impl Host {
    /// A host rooted at `%APPDATA%\dev.cyron.uninstaller`.
    pub fn from_environment() -> Self {
        let data_dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|root| root.join(APP_IDENTIFIER));
        Self::with_data_dir(data_dir)
    }

    /// A host rooted at an explicit folder; tests use a temporary one.
    pub fn with_data_dir(data_dir: Option<PathBuf>) -> Self {
        Self {
            inner: Arc::new(HostInner {
                data_dir,
                sink: RwLock::new(None),
            }),
        }
    }

    /// Routes every later `emit` to `sink`. Only one sink is kept: the window
    /// that owns the host fans events out to its views.
    pub fn set_event_sink(&self, sink: impl Fn(HostEvent) + Send + Sync + 'static) {
        if let Ok(mut slot) = self.inner.sink.write() {
            *slot = Some(Arc::new(sink));
        }
    }

    /// Mirrors the old `app.path()` accessor so call sites read the same.
    pub fn path(&self) -> HostPaths<'_> {
        HostPaths { host: self }
    }

    /// Reports progress. A host without a listener drops the event, which is
    /// the same as a closed window: nobody is waiting for it.
    pub fn emit<T: Any + Send>(&self, name: &str, payload: T) -> Result<(), String> {
        let sink = self
            .inner
            .sink
            .read()
            .map_err(|_| "The event sink is unavailable.".to_string())?
            .clone();
        if let Some(sink) = sink {
            sink(HostEvent {
                name: name.to_string(),
                payload: Box::new(payload),
            });
        }
        Ok(())
    }
}

pub struct HostPaths<'a> {
    host: &'a Host,
}

impl HostPaths<'_> {
    pub fn app_data_dir(&self) -> Result<PathBuf, String> {
        self.host
            .inner
            .data_dir
            .clone()
            .ok_or_else(|| "%APPDATA% is not set for this account.".to_string())
    }
}

/// Runs blocking work on its own thread and resolves when it finishes, so an
/// async command never stalls the executor that polls it.
pub async fn spawn_blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (sender, receiver) = futures_channel::oneshot::channel();
    std::thread::Builder::new()
        .name("cyron-worker".into())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .map_err(|error| format!("Windows could not start a worker thread: {error}"))?;
    receiver
        .await
        .map_err(|_| "The worker thread stopped before it finished.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn emitted_payloads_reach_the_sink_with_their_type() {
        let host = Host::with_data_dir(None);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = Arc::clone(&seen);
        host.set_event_sink(move |event| {
            let value = *event.payload.downcast::<u32>().expect("u32 payload");
            sink_seen.lock().unwrap().push((event.name, value));
        });
        host.emit("progress", 7u32).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![("progress".to_string(), 7)]);
    }

    #[test]
    fn missing_data_dir_is_an_error_not_a_panic() {
        let host = Host::with_data_dir(None);
        assert!(host.path().app_data_dir().is_err());
    }
}
