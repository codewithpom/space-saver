//! The chat panel: one `claude` process per question, allowed only this app's tools.

use crate::claude::{find_claude, this_exe};
use crate::commands::{Reply, blocking};
use crate::event::Event;
use crate::job::Job;
use claude_link::chat::{self, Line};
use contracts::{AppError, AppResult};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_QUESTION: usize = 8000;
const TIME_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long the process may take to exit after its answer is complete.
const EXIT_WAIT: Duration = Duration::from_secs(5);
const GATHER: Duration = Duration::from_millis(50);
const ERROR_TAIL: usize = 2000;
const SESSION_GONE: &str = "No conversation found";

/// `CLAUDE_CODE_*` settings of the person's own, which the child still needs: how to sign
/// in, and where Git is installed.
const KEPT: [&str; 5] = [
    "CLAUDE_CODE_OAUTH_",
    "CLAUDE_CODE_USE_",
    "CLAUDE_CODE_SKIP_",
    "CLAUDE_CODE_CLIENT_",
    "CLAUDE_CODE_GIT_BASH_PATH",
];

struct Run {
    job: Job,
    stopped: AtomicBool,
}

impl Run {
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.job.kill();
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Talk {
    session: Option<String>,
    running: Option<Arc<Run>>,
    /// Goes up when the person starts a new conversation.
    conversation: u64,
}

#[derive(Default)]
pub struct Chat(Arc<Mutex<Talk>>);

fn lock(talk: &Mutex<Talk>) -> MutexGuard<'_, Talk> {
    talk.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Answer {
    session: Option<String>,
    /// Anything was shown to the person.
    shown: bool,
    done: bool,
    error: Option<String>,
    errors_printed: String,
    session_gone: bool,
    timed_out: bool,
}

#[tauri::command]
pub async fn chat_send(app: AppHandle, chat: State<'_, Chat>, text: String) -> Reply<()> {
    let talk = chat.0.clone();
    blocking(move || send(&app, &talk, &text)).await
}

#[tauri::command]
pub async fn chat_stop(chat: State<'_, Chat>) -> Reply<()> {
    let running = lock(&chat.0).running.clone();
    if let Some(run) = running {
        run.stop();
    }
    Ok(())
}

#[tauri::command]
pub async fn chat_reset(chat: State<'_, Chat>) -> Reply<()> {
    let mut talk = lock(&chat.0);
    talk.session = None;
    talk.conversation += 1;
    if let Some(run) = talk.running.take() {
        run.stop();
    }
    Ok(())
}

fn send(app: &AppHandle, talk: &Mutex<Talk>, question: &str) -> AppResult<()> {
    let question = question.trim();
    if question.is_empty() {
        return Err(AppError::Invalid("Type a question first.".into()));
    }
    if question.chars().count() > MAX_QUESTION {
        return Err(AppError::Invalid(format!("Keep the question under {MAX_QUESTION} characters.")));
    }
    let exe = this_exe()?;
    let claude = find_claude()
        .ok_or_else(|| AppError::NotFound("Claude Code (claude.exe) was not found on this computer.".into()))?;
    let folder = std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("space-saver").join("chat"))
        .ok_or_else(|| AppError::Other("Windows did not set %LOCALAPPDATA%.".into()))?;
    std::fs::create_dir_all(&folder)
        .map_err(|e| AppError::Other(format!("Could not create the chat folder: {e}")))?;

    let (run, mut session, conversation) = {
        let mut talk = lock(talk);
        if talk.running.is_some() {
            return Err(AppError::Refused("Claude is still answering the last question.".into()));
        }
        let job = Job::new().map_err(|e| AppError::Other(format!("Could not start Claude Code: {e}")))?;
        let run = Arc::new(Run { job, stopped: AtomicBool::new(false) });
        talk.running = Some(run.clone());
        (run, talk.session.clone(), talk.conversation)
    };

    let ask_with =
        |session: Option<&str>| ask(app, &run, &claude, &chat::arguments(&exe, session), &folder, question);
    let mut answer = ask_with(session.as_deref());
    // A conversation that Claude Code no longer has starts over, once.
    if session.is_some()
        && answer.as_ref().is_ok_and(|a| a.session_gone && !a.shown)
        && !run.is_stopped()
    {
        session = None;
        answer = ask_with(None);
    }

    let mut talk = lock(talk);
    if talk.running.as_ref().is_some_and(|r| Arc::ptr_eq(r, &run)) {
        talk.running = None;
    }
    let answer = match answer {
        Ok(answer) => answer,
        Err(_) if run.is_stopped() => return Ok(()),
        Err(e) => return Err(e),
    };
    let failed = !run.is_stopped() && (answer.timed_out || !answer.done || answer.error.is_some());
    if talk.conversation == conversation {
        // A failed attempt still keeps an earlier conversation.
        talk.session = if failed { session } else { answer.session.or(session) };
    }
    if !failed {
        return Ok(());
    }
    Err(AppError::Other(if answer.timed_out {
        "Claude took more than 5 minutes, so it was stopped.".into()
    } else if let Some(error) = answer.error {
        error
    } else if answer.errors_printed.is_empty() {
        "Claude Code stopped without an answer.".into()
    } else {
        answer.errors_printed
    }))
}

fn start(run: &Run, claude: &Path, arguments: &[String], folder: &Path) -> AppResult<Child> {
    let failed = |e: std::io::Error| AppError::Other(format!("Could not start Claude Code: {e}"));
    let mut command = Command::new(claude);
    command
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    // Left over from a Claude Code session the app may have been started from.
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        let inherited = upper == "CLAUDECODE"
            || upper.starts_with("CLAUDE_CODE_") && !KEPT.iter().any(|p| upper.starts_with(p));
        if inherited {
            command.env_remove(name);
        }
    }
    let mut child = command.spawn().map_err(failed)?;
    if let Err(e) = run.job.add(&child) {
        // Without the job it could outlive the app, so it does not run at all.
        let _ = child.kill();
        let _ = child.wait();
        return Err(failed(e));
    }
    if run.is_stopped() {
        run.job.kill();
    }
    Ok(child)
}

enum Output {
    Line(Line, Option<String>),
    SessionGone,
}

fn ask(
    app: &AppHandle,
    run: &Arc<Run>,
    claude: &Path,
    arguments: &[String],
    folder: &Path,
    question: &str,
) -> AppResult<Answer> {
    let mut child = start(run, claude, arguments, folder)?;
    let (Some(mut input), Some(output), Some(errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        run.job.kill();
        return Err(AppError::Other("Could not talk to Claude Code.".into()));
    };

    let (lines, received) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut bytes = Vec::new();
        while output.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&bytes);
            let line = chat::read_line(text.trim());
            let session = serde_json::from_str::<Value>(text.trim())
                .ok()
                .and_then(|v| v["session_id"].as_str().map(String::from));
            if matches!(line, Line::Done { error: Some(_), .. }) && text.contains(SESSION_GONE) {
                let _ = lines.send(Output::SessionGone);
            }
            if lines.send(Output::Line(line, session)).is_err() {
                break;
            }
            bytes.clear();
        }
    });
    let error_reader = thread::spawn(move || tail(errors));

    // Ends the process if it runs too long, or lingers once its answer is complete.
    let (finished, watch) = mpsc::channel::<bool>();
    let watched = run.clone();
    let watchdog = thread::spawn(move || {
        match watch.recv_timeout(TIME_LIMIT) {
            Ok(true) => {
                if watch.recv_timeout(EXIT_WAIT) == Err(mpsc::RecvTimeoutError::Timeout) {
                    watched.job.kill();
                }
                false
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                watched.job.kill();
                true
            }
            _ => false,
        }
    });

    // A process that has already ended is explained by what it printed.
    let _ = input.write_all(question.as_bytes());
    drop(input);

    let mut answer = Answer::default();
    gather(app, run, &received, &finished, &mut answer);
    // The pipes are closed, so the process has ended or is about to.
    if let Err(e) = child.wait() {
        eprintln!("could not wait for Claude Code: {e}");
    }
    drop(finished);
    answer.timed_out = watchdog.join().unwrap_or(false) && !answer.done;
    // Anything it left behind must not keep the error pipe open.
    run.job.kill();
    let _ = reader.join();
    answer.errors_printed = error_reader.join().unwrap_or_default();
    let succeeded = answer.done && answer.error.is_none();
    answer.session_gone |= !succeeded && answer.errors_printed.contains(SESSION_GONE);
    Ok(answer)
}

/// Passes the answer on, joining pieces that arrive close together.
fn gather(
    app: &AppHandle,
    run: &Run,
    received: &mpsc::Receiver<Output>,
    finished: &mpsc::Sender<bool>,
    answer: &mut Answer,
) {
    let mut waiting = String::new();
    let mut since = Instant::now();
    let flush = |waiting: &mut String, shown: &mut bool| {
        if !waiting.is_empty() && !run.is_stopped() {
            *shown = true;
            Event::ChatText { text: std::mem::take(waiting) }.emit(app);
        }
    };
    loop {
        let next = if waiting.is_empty() {
            received.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            received.recv_timeout(GATHER.saturating_sub(since.elapsed()))
        };
        match next {
            Ok(Output::SessionGone) => answer.session_gone = true,
            Ok(Output::Line(line, session)) => {
                if session.is_some() {
                    answer.session = session;
                }
                match line {
                    Line::Text(text) => {
                        if waiting.is_empty() {
                            since = Instant::now();
                        }
                        waiting.push_str(&text);
                    }
                    Line::Tool(name) => {
                        flush(&mut waiting, &mut answer.shown);
                        if !run.is_stopped() {
                            answer.shown = true;
                            Event::ChatTool { name }.emit(app);
                        }
                    }
                    Line::Done { error, .. } => {
                        answer.done = true;
                        answer.error = error;
                        // Fails only if the watchdog has already ended the process.
                        let _ = finished.send(true);
                    }
                    Line::Other => {}
                }
                if since.elapsed() >= GATHER {
                    flush(&mut waiting, &mut answer.shown);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => flush(&mut waiting, &mut answer.shown),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    flush(&mut waiting, &mut answer.shown);
}

/// The last part of what was written to standard error.
fn tail(mut errors: impl Read) -> String {
    let mut kept = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(read @ 1..) = errors.read(&mut chunk) {
        kept.extend_from_slice(&chunk[..read]);
        kept.drain(..kept.len().saturating_sub(ERROR_TAIL));
    }
    String::from_utf8_lossy(&kept).trim().to_string()
}
