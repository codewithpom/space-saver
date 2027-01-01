//! MCP server for AI clients, and the local pipe that connects it to the running app.
//! Nothing here can approve or remove a chosen path: `AppBackend` has no such method.

mod server;
mod text;
mod win;

pub mod pipe;

use contracts::{AppBackend, AppError, AppResult};
use rmcp::ServiceExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

const START_WAIT: Duration = Duration::from_secs(20);
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Serves MCP over the given streams until the client closes them.
pub async fn serve_stream<R, W>(backend: Arc<dyn AppBackend>, r: R, w: W) -> AppResult<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let service = server::Server::new(backend)
        .serve((r, w))
        .await
        .map_err(|e| AppError::Other(format!("MCP start failed: {e}")))?;
    service
        .waiting()
        .await
        .map_err(|e| AppError::Other(format!("MCP server stopped: {e}")))?;
    Ok(())
}

/// Serves MCP on stdio, forwarding every call to the app. Starts the app if it is closed.
pub fn run_bridge(pipe: &str, start_app: Option<&Path>) -> AppResult<()> {
    let backend = connect_or_start(pipe, start_app)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| AppError::Other(format!("Could not start the MCP bridge: {e}")))?;
    let result = runtime.block_on(serve_stream(
        Arc::new(backend),
        tokio::io::stdin(),
        tokio::io::stdout(),
    ));
    // Tokio reads stdin on a thread that may stay blocked, so do not wait for it.
    runtime.shutdown_background();
    result
}

fn connect_or_start(pipe: &str, start_app: Option<&Path>) -> AppResult<pipe::RemoteBackend> {
    let first = pipe::RemoteBackend::connect(pipe, Duration::from_millis(300));
    let (Err(_), Some(app)) = (&first, start_app) else {
        return first;
    };
    // The app outlives the bridge and must not hold the client's stdio pipes open.
    win::keep_std_handles_private();
    Command::new(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| AppError::Other(format!("Space Saver is not running and could not be started: {e}")))?;
    pipe::RemoteBackend::connect(pipe, START_WAIT)
}

/// Stable for this Windows user and different for every other user.
pub fn default_pipe_name() -> AppResult<String> {
    win::current_user_sid()
        .map(|sid| format!("space-saver-{sid}"))
        .map_err(|e| AppError::Other(format!("Could not identify the current user: {e}")))
}
