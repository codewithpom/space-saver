//! Named pipe between the MCP bridge and the app: one `AppRequest` JSON line, then one reply line
//! holding `{"ok": ...}` or `{"error": AppError}`.

use crate::win::{self, OwnerOnly};
use contracts::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::oneshot;

const MAX_LINE: usize = 16 * 1024 * 1024;
const RECONNECT_WAIT: Duration = Duration::from_secs(3);
const MAX_IDLE: usize = 4;
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
const ERROR_FILE_NOT_FOUND: i32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reply<T> {
    Ok(T),
    Error(AppError),
}

fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// The running pipe server. Dropping it also stops it.
#[must_use = "dropping the server stops it"]
pub struct PipeServer {
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PipeServer {
    /// Stops accepting and closes every connection.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            // Fails only if the server thread already ended.
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("pipe server thread panicked");
        }
    }
}

fn instance(path: &str, security: &OwnerOnly, first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = security.attributes();
    // SAFETY: `attributes` and the descriptor it points to live across the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(path, (&raw mut attributes).cast())
    }
}

/// Answers pipe clients on background threads. Fails if the name is already taken.
pub fn serve_app(backend: Arc<dyn AppBackend>, name: &str) -> AppResult<PipeServer> {
    let failed = |e: io::Error| AppError::Other(format!("Could not open the app pipe: {e}"));
    // One async thread, so that ending it also drops, and closes, every connection.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(failed)?;
    let path = pipe_path(name);
    let security = OwnerOnly::new().map_err(failed)?;
    let first = {
        let _guard = runtime.enter();
        instance(&path, &security, true)
    };
    let first = match first {
        Ok(first) => first,
        Err(e) => {
            // A plain drop would panic if the caller is itself inside a runtime.
            runtime.shutdown_background();
            return Err(failed(e));
        }
    };
    let (shutdown, stopped) = oneshot::channel();
    let thread = thread::Builder::new()
        .name("space-saver-pipe".into())
        .spawn(move || {
            runtime.block_on(async {
                tokio::select! {
                    _ = stopped => {}
                    () = accept(backend, path, security, first) => {}
                }
            });
            runtime.shutdown_background();
        })
        .map_err(failed)?;
    Ok(PipeServer { shutdown: Some(shutdown), thread: Some(thread) })
}

async fn accept(backend: Arc<dyn AppBackend>, path: String, security: OwnerOnly, mut waiting: NamedPipeServer) {
    loop {
        let connected = waiting.connect().await;
        // Make the next instance before handing this one off, so the name never disappears.
        let next = loop {
            match instance(&path, &security, false) {
                Ok(next) => break next,
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        };
        let client = std::mem::replace(&mut waiting, next);
        if connected.is_ok() {
            tokio::spawn(serve_client(backend.clone(), client));
        }
    }
}

/// Runs until the client leaves or sends something invalid.
async fn serve_client(backend: Arc<dyn AppBackend>, pipe: NamedPipeServer) {
    let (read, mut write) = tokio::io::split(pipe);
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut limited = (&mut read).take(MAX_LINE as u64 + 1);
        if limited.read_until(b'\n', &mut line).await.is_err() || line.last() != Some(&b'\n') || line.len() > MAX_LINE + 1 {
            return;
        }
        let Ok(request) = serde_json::from_slice::<AppRequest>(&line) else {
            return;
        };
        let backend = backend.clone();
        let result = tokio::task::spawn_blocking(move || dispatch(backend.as_ref(), request))
            .await
            .unwrap_or_else(|_| Err(AppError::Other("The app hit an internal error.".into())));
        let reply = match result {
            Ok(value) => Reply::Ok(value),
            Err(e) => Reply::Error(e),
        };
        let Ok(mut bytes) = serde_json::to_vec(&reply) else {
            return;
        };
        if bytes.len() > MAX_LINE {
            let too_large = Reply::<Value>::Error(AppError::Other("The answer is too large. Ask for less.".into()));
            let Ok(short) = serde_json::to_vec(&too_large) else {
                return;
            };
            bytes = short;
        }
        bytes.push(b'\n');
        if write.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

fn dispatch(backend: &dyn AppBackend, request: AppRequest) -> AppResult<Value> {
    fn json<T: Serialize>(result: AppResult<T>) -> AppResult<Value> {
        serde_json::to_value(result?).map_err(|e| AppError::Other(format!("Could not encode the answer: {e}")))
    }
    match request {
        AppRequest::DiskOverview => json(backend.disk_overview()),
        AppRequest::TopItems(query) => json(backend.top_items(query)),
        AppRequest::Search(query) => json(backend.search(query)),
        AppRequest::ExplainPath { path } => json(backend.explain_path(&path)),
        AppRequest::FindJunk => json(backend.find_junk()),
        AppRequest::WhatGrew { drive, since_days, limit } => json(backend.what_grew(&drive, since_days, limit)),
        AppRequest::ProposeCleanup { items } => json(backend.propose_cleanup(items)),
        AppRequest::CleanSafe { recipe_ids } => json(backend.clean_safe(recipe_ids)),
        AppRequest::CleanupStatus => json(backend.cleanup_status()),
    }
}

/// Opens a connection, waiting up to `timeout` for the app to listen.
fn open(path: &str, timeout: Duration) -> AppResult<File> {
    let start = Instant::now();
    let file = loop {
        let attempt = OpenOptions::new()
            .read(true)
            .write(true)
            // The server may learn who we are but may not act as us.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(path);
        match attempt {
            Ok(file) => break file,
            Err(e) if start.elapsed() >= timeout => {
                return Err(AppError::Other(match e.raw_os_error() {
                    Some(ERROR_FILE_NOT_FOUND) => "Space Saver is not running.".into(),
                    _ => format!("Space Saver is not running or cannot be reached: {e}"),
                }));
            }
            Err(_) => thread::sleep(Duration::from_millis(30)),
        }
    };
    // Another user could have taken the name first.
    let owner = win::owner_sid(file.as_raw_handle());
    let me = win::current_user_sid();
    match (owner, me) {
        (Ok(owner), Ok(me)) if owner == me => Ok(file),
        _ => Err(AppError::Refused("The app pipe does not belong to the current user.".into())),
    }
}

fn exchange(mut pipe: &File, request: &[u8]) -> io::Result<Vec<u8>> {
    pipe.write_all(request)?;
    let mut line = Vec::new();
    io::BufReader::new(pipe.take(MAX_LINE as u64 + 1)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "incomplete reply"));
    }
    Ok(line)
}

/// The app, reached over its pipe. Calls from several threads run side by side.
pub struct RemoteBackend {
    path: String,
    idle: Mutex<Vec<File>>,
}

impl RemoteBackend {
    pub fn connect(name: &str, timeout: Duration) -> AppResult<Self> {
        let path = pipe_path(name);
        let first = open(&path, timeout)?;
        Ok(Self { path, idle: Mutex::new(vec![first]) })
    }

    fn idle(&self) -> std::sync::MutexGuard<'_, Vec<File>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn call<T: DeserializeOwned>(&self, request: &AppRequest) -> AppResult<T> {
        // These change things, so they are sent once, on a connection known to be fresh.
        let once = matches!(request, AppRequest::CleanSafe { .. } | AppRequest::ProposeCleanup { .. });
        let mut line = serde_json::to_vec(request)
            .map_err(|e| AppError::Invalid(format!("Could not encode the request: {e}")))?;
        if line.len() > MAX_LINE {
            return Err(AppError::Invalid("The request is too large.".into()));
        }
        line.push(b'\n');

        if !once {
            let pooled = self.idle().pop();
            if let Some(pipe) = pooled {
                match exchange(&pipe, &line) {
                    Ok(reply) => return self.finish(pipe, &reply),
                    // The app probably restarted, so the other idle connections are dead too.
                    Err(_) => self.idle().clear(),
                }
            }
        }
        let pipe = open(&self.path, RECONNECT_WAIT)?;
        let reply = exchange(&pipe, &line).map_err(|e| {
            AppError::Other(if once {
                format!("Lost the connection to Space Saver, so the result is unknown. Check cleanup_status before asking again. ({e})")
            } else {
                format!("Lost the connection to Space Saver: {e}")
            })
        })?;
        self.finish(pipe, &reply)
    }

    fn finish<T: DeserializeOwned>(&self, pipe: File, reply: &[u8]) -> AppResult<T> {
        let reply: Reply<T> = serde_json::from_slice(reply)
            .map_err(|e| AppError::Other(format!("Space Saver sent an unreadable answer: {e}")))?;
        let mut idle = self.idle();
        if idle.len() < MAX_IDLE {
            idle.push(pipe);
        }
        match reply {
            Reply::Ok(value) => Ok(value),
            Reply::Error(e) => Err(e),
        }
    }
}

impl AppBackend for RemoteBackend {
    fn disk_overview(&self) -> AppResult<Overview> {
        self.call(&AppRequest::DiskOverview)
    }
    fn top_items(&self, query: ItemQuery) -> AppResult<Page> {
        self.call(&AppRequest::TopItems(query))
    }
    fn search(&self, query: ItemQuery) -> AppResult<Page> {
        self.call(&AppRequest::Search(query))
    }
    fn explain_path(&self, path: &str) -> AppResult<Explanation> {
        self.call(&AppRequest::ExplainPath { path: path.into() })
    }
    fn find_junk(&self) -> AppResult<Vec<Finding>> {
        self.call(&AppRequest::FindJunk)
    }
    fn what_grew(&self, drive: &str, since_days: u32, limit: usize) -> AppResult<GrowthReport> {
        self.call(&AppRequest::WhatGrew { drive: drive.into(), since_days, limit })
    }
    fn propose_cleanup(&self, items: Vec<ProposedItem>) -> AppResult<ProposalResult> {
        self.call(&AppRequest::ProposeCleanup { items })
    }
    fn clean_safe(&self, recipe_ids: Vec<String>) -> AppResult<CleanupReport> {
        self.call(&AppRequest::CleanSafe { recipe_ids })
    }
    fn cleanup_status(&self) -> AppResult<Vec<CartItem>> {
        self.call(&AppRequest::CleanupStatus)
    }
}
