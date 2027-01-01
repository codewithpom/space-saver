//! The admin helper's server and the app's client. Nothing here, or in what it
//! calls, changes anything on disk.

use crate::pipe::{self, Handle, PipeEnd};
use crate::watch;
use contracts::{HelperReply, HelperRequest, read_frame, write_frame};
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};

/// A random pipe name, without the `\\.\pipe\` prefix.
pub fn new_pipe_name() -> String {
    format!("space-saver-{}", uuid::Uuid::new_v4().simple())
}

pub struct ServeOptions {
    pub pipe: String,
    pub client_sid: Option<String>,
    pub parent_pid: Option<u32>,
}

/// Replies from several threads, one whole frame at a time.
pub(crate) struct Replies(Mutex<PipeEnd>);

impl Replies {
    /// False once the client can no longer be reached.
    pub fn send(&self, reply: &HelperReply) -> bool {
        let mut pipe = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        write_frame(&mut *pipe, reply).is_ok()
    }
}

/// Serves one client. Returns when it leaves, sends `Stop`, or the parent exits.
pub fn serve(options: ServeOptions) -> io::Result<()> {
    let invalid = |what| io::Error::new(io::ErrorKind::InvalidInput, what);
    if options.pipe.is_empty() || options.pipe.contains(['\\', '\0']) {
        return Err(invalid("invalid pipe name"));
    }
    let sid = match options.client_sid {
        // The SID goes into a security descriptor string, so allow nothing else in it.
        Some(sid)
            if sid.starts_with("S-1-")
                && sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-') =>
        {
            sid
        }
        Some(_) => return Err(invalid("invalid user SID")),
        None => pipe::current_user_sid()?,
    };
    let parent = options
        .parent_pid
        .map(|pid| pipe::watch_process(pid).map(Arc::new))
        .transpose()?;
    let parent: Vec<Arc<Handle>> = parent.into_iter().collect();

    let server = Arc::new(pipe::create_server(&options.pipe, &sid)?);
    if !pipe::accept(&server, &parent)? {
        return Ok(());
    }
    if let Some(expected) = options.parent_pid {
        let mut client = 0;
        // SAFETY: a connected server handle and a valid out-pointer.
        unsafe { GetNamedPipeClientProcessId(server.raw(), &mut client) }
            .map_err(io::Error::other)?;
        if client != expected {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "client is not the parent process",
            ));
        }
    }

    // Unblocks replies that the client is no longer reading.
    let stop = Arc::new(Handle::event()?);
    let mut wake = parent.clone();
    wake.push(stop.clone());
    let replies = Arc::new(Replies(Mutex::new(PipeEnd { pipe: server.clone(), wake })));
    let cancel = Arc::new(AtomicBool::new(false));
    let (scans, scanner) = spawn_scanner(replies.clone(), cancel.clone())?;
    let mut watchers: HashMap<char, JoinHandle<()>> = HashMap::new();
    let mut requests = PipeEnd { pipe: server, wake: parent };

    let result = loop {
        match read_frame::<HelperRequest>(&mut requests) {
            Ok(HelperRequest::Ping) => {
                replies.send(&HelperReply::Pong {
                    version: env!("CARGO_PKG_VERSION").into(),
                    elevated: pipe::is_elevated(),
                });
            }
            // The scan thread only ends after `scans` is dropped.
            Ok(HelperRequest::Scan { root }) => {
                if scans.send(root).is_err() {
                    break Err(io::Error::other("scan thread stopped"));
                }
            }
            Ok(HelperRequest::Watch { drive }) => {
                if let Err(e) = watch::start(&drive, &mut watchers, &replies, &stop) {
                    break Err(e);
                }
            }
            Ok(HelperRequest::Stop) => break Ok(()),
            // The client left or the parent exited.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionAborted
                ) =>
            {
                break Ok(());
            }
            Err(e) => break Err(e),
        }
    };

    cancel.store(true, Ordering::Relaxed);
    stop.set();
    drop(scans);
    // A thread that panicked has already stopped, which is all we need here.
    let _ = scanner.join();
    for watcher in watchers.into_values() {
        let _ = watcher.join();
    }
    result
}

/// Scans run one at a time, in the order asked.
fn spawn_scanner(
    replies: Arc<Replies>,
    cancel: Arc<AtomicBool>,
) -> io::Result<(mpsc::Sender<String>, JoinHandle<()>)> {
    let (sender, roots) = mpsc::channel::<String>();
    let thread = thread::Builder::new().name("helper-scan".into()).spawn(move || {
        for root in roots {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            crate::scan(Path::new(&root), &cancel, &mut |event| {
                if !replies.send(&HelperReply::Event(event)) {
                    cancel.store(true, Ordering::Relaxed);
                }
            });
        }
    })?;
    Ok((sender, thread))
}

/// The sending half of a [`Client`].
pub struct Sender(PipeEnd);

impl Sender {
    pub fn send(&mut self, request: &HelperRequest) -> io::Result<()> {
        write_frame(&mut self.0, request)
    }
}

/// The receiving half of a [`Client`].
pub struct Receiver(PipeEnd);

impl Receiver {
    /// Blocks until the next reply. Fails once the helper is gone.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> io::Result<HelperReply> {
        read_frame(&mut self.0)
    }
}

pub struct Client {
    sender: Sender,
    receiver: Receiver,
}

impl Client {
    pub fn connect(pipe: &str, timeout: Duration) -> io::Result<Self> {
        let handle = Arc::new(pipe::open_client(pipe, timeout)?);
        Ok(Client {
            sender: Sender(PipeEnd { pipe: handle.clone(), wake: Vec::new() }),
            receiver: Receiver(PipeEnd { pipe: handle, wake: Vec::new() }),
        })
    }

    pub fn send(&mut self, request: &HelperRequest) -> io::Result<()> {
        self.sender.send(request)
    }

    /// Blocks until the next reply. Fails once the helper is gone.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> io::Result<HelperReply> {
        self.receiver.next()
    }

    /// The pipe closes once both halves are dropped.
    pub fn split(self) -> (Sender, Receiver) {
        (self.sender, self.receiver)
    }

    pub(crate) fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0;
        // SAFETY: a connected pipe handle and a valid out-pointer.
        unsafe { GetNamedPipeServerProcessId(self.sender.0.pipe.raw(), &mut pid) }
            .map_err(io::Error::other)?;
        Ok(pid)
    }
}
