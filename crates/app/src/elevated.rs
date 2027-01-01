//! Scanning a drive, with the read-only admin helper when the person asks for it.

use crate::{AppCore, AppEvent};
use contracts::{AppError, AppResult, HelperReply, HelperRequest, ScanEvent};
use scanner::helper::{Client, Receiver, Sender};
use std::path::Path;
use std::sync::{Arc, Weak, mpsc};
use std::thread;
use std::time::Duration;

const CONNECT_WAIT: Duration = Duration::from_secs(20);

/// A running helper, kept so Windows asks for permission only once.
pub(crate) struct Session {
    requests: Sender,
    scans: mpsc::Receiver<ScanEvent>,
}

impl AppCore {
    /// Scans a whole drive such as `C:`. Admin rights are only asked for when `as_admin`.
    pub fn scan_drive(self: &Arc<Self>, drive: &str, as_admin: bool, helper_exe: &Path) -> AppResult<()> {
        let mut letters = drive.chars();
        let letter = match (letters.next(), letters.as_str()) {
            (Some(c), ":" | r":\") if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
            _ => return Err(AppError::Invalid(format!("{drive} is not a drive"))),
        };
        let root = format!(r"{letter}:\");
        if !as_admin {
            return self.scan_here(&root);
        }
        let mut helper = self
            .helper
            .try_lock()
            .map_err(|_| AppError::Refused("A scan is already running.".into()))?;

        // A helper that has since stopped is replaced once.
        // Watching starts first, so nothing changed during the scan is missed. It is
        // asked for every time, which restarts a watch that was lost.
        let requests = [
            HelperRequest::Watch { drive: format!("{letter}:") },
            HelperRequest::Scan { root: root.clone() },
        ];
        let send = |session: &mut Session| requests.iter().try_for_each(|r| session.requests.send(r));
        let alive = helper.as_mut().is_some_and(|s| send(s).is_ok());
        if !alive {
            *helper = None;
            let started = self.start_helper(helper_exe).and_then(|mut session| {
                send(&mut session).map_err(|e| lost(&e))?;
                Ok(session)
            });
            match started {
                Ok(session) => *helper = Some(session),
                // The window says this is the slower scan and offers admin rights again.
                Err(e) if declined(&e) => return self.scan_here(&root),
                Err(e) => {
                    self.emit(AppEvent::ScanFailed { message: e.to_string() });
                    return Err(e);
                }
            }
        }
        let Some(session) = helper.as_mut() else { return Err(AppError::Other("The scan helper stopped.".into())) };

        let mut ended = false;
        let result = self.scan_with(|sink| {
            while let Ok(event) = session.scans.recv() {
                let last = matches!(event, ScanEvent::Finished { .. } | ScanEvent::Failed { .. });
                sink(event);
                if last {
                    ended = true;
                    break;
                }
            }
        });
        // Replies still on the way would be mistaken for the next scan's.
        if !ended {
            *helper = None;
        }
        result
    }

    fn start_helper(self: &Arc<Self>, helper_exe: &Path) -> AppResult<Session> {
        let client: Client = scanner::launch_elevated(helper_exe, CONNECT_WAIT)?;
        let (requests, replies) = client.split();
        let (sender, scans) = mpsc::channel();
        let changes = crate::watch_changes(self.clone()).map_err(|e| lost(&e))?;
        let core = Arc::downgrade(self);
        thread::Builder::new()
            .name("helper-replies".into())
            .spawn(move || read_replies(replies, sender, changes, core))
            .map_err(|e| lost(&e))?;
        Ok(Session { requests, scans })
    }
}

/// The scanner reports a refused Windows prompt only through its message.
fn declined(e: &AppError) -> bool {
    matches!(e, AppError::Other(message) if message.starts_with("Administrator permission was declined"))
}

fn lost(e: &std::io::Error) -> AppError {
    AppError::Other(format!("The scan helper stopped: {e}"))
}

fn read_replies(
    mut replies: Receiver,
    scans: mpsc::Sender<ScanEvent>,
    changes: mpsc::Sender<Vec<String>>,
    core: Weak<AppCore>,
) {
    let stopped = |message: String| {
        if let Some(core) = core.upgrade() {
            core.watch_stopped(message);
        }
    };
    loop {
        match replies.next() {
            Ok(HelperReply::Event(ScanEvent::FoldersChanged { paths })) => {
                // Fails only if the thread that updates the map has ended.
                let _ = changes.send(paths);
            }
            Ok(HelperReply::Event(ScanEvent::WatchLost { message })) => {
                stopped(format!("The map is no longer updating. {message}"));
            }
            Ok(HelperReply::Event(event)) => {
                let _ = scans.send(event);
            }
            Ok(HelperReply::Pong { .. }) => {}
            Err(e) => return stopped(lost(&e).to_string()),
        }
    }
}
