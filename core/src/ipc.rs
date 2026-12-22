//! The private line between the command line tool and the running daemon. Only root can use it.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use crate::config::{data_dir, socket_path};
use crate::daemon::DaemonState;
use crate::files::make_private_dir;

pub const MAX_REQUEST_BYTES: u64 = 4096;
const MAX_CONNECTIONS: usize = 32;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IpcRequest {
    Status,
    /// Read the settings and rules again.
    Reload,
    /// Read the community lists again.
    ReloadLists,
    SleepTimer {
        minutes: u64,
    },
    AbLoop {
        mode: String,
        a_ms: u64,
        b_ms: u64,
    },
    DailyReset,
    Shutdown,
}

pub fn is_ipc_uid_allowed(uid: u32) -> bool {
    uid == 0
}

pub fn bind_ipc_listener() -> Result<UnixListener, String> {
    let path = socket_path();
    make_private_dir(&data_dir()).map_err(|e| format!("mkdir {}: {e}", data_dir().display()))?;
    // Left over from a daemon that was killed.
    let _ = fs::remove_file(&path);
    // SAFETY: changing the file mode mask has no other effect.
    let mask = unsafe { libc::umask(0o177) };
    let listener = UnixListener::bind(&path);
    unsafe { libc::umask(mask) };
    listener.map_err(|e| format!("listen on {}: {e}", path.display()))
}

pub async fn run_ipc_server(listener: UnixListener, state: Arc<DaemonState>) {
    let free_slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        let is_allowed = stream.peer_cred().is_ok_and(|peer| is_ipc_uid_allowed(peer.uid()));
        let Some(slot) = Arc::clone(&free_slots).try_acquire_owned().ok().filter(|_| is_allowed) else { continue };
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            let _slot = slot;
            let (reader, mut writer) = stream.into_split();
            let Ok(Ok(line)) = timeout(Duration::from_secs(2), read_bounded_ipc_line(reader)).await else { return };
            let reply = format!("{}\n", answer(&line, state).await);
            // The command may have been stopped in the meantime.
            let _ = timeout(Duration::from_secs(2), writer.write_all(reply.as_bytes())).await;
        });
    }
}

async fn answer(line: &str, state: Arc<DaemonState>) -> Value {
    let error = |message: String| json!({ "ok": false, "error": message });
    match serde_json::from_str::<IpcRequest>(line) {
        // Many commands start other programs, and the proxy must not wait for them.
        Ok(request) => match tokio::task::spawn_blocking(move || state.handle(request)).await {
            Ok(reply) => reply,
            Err(e) => error(format!("the command crashed: {e}")),
        },
        Err(e) => error(format!("bad ipc request: {e}")),
    }
}

pub async fn read_bounded_ipc_line(reader: impl AsyncRead + Unpin) -> Result<String, String> {
    let mut line = String::new();
    let mut reader = tokio::io::BufReader::new(reader.take(MAX_REQUEST_BYTES + 1));
    reader.read_line(&mut line).await.map_err(|e| format!("ipc read: {e}"))?;
    let len = line.len() as u64;
    if len == 0 {
        return Err("empty ipc request".into());
    }
    if len > MAX_REQUEST_BYTES || (len == MAX_REQUEST_BYTES && !line.ends_with('\n')) {
        return Err(format!("ipc line exceeds {MAX_REQUEST_BYTES} bytes"));
    }
    Ok(line)
}

/// Sends a command to the daemon and waits for its answer.
pub fn send_ipc(request: &IpcRequest) -> Result<Value, String> {
    let mut stream = UnixStream::connect(socket_path()).map_err(|e| format!("daemon not reachable: {e}"))?;
    let exchange = || -> std::io::Result<Value> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        stream.write_all(format!("{}\n", serde_json::to_string(request)?).as_bytes())?;
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply)?;
        Ok(serde_json::from_str(&reply)?)
    };
    exchange().map_err(|e| format!("ipc: {e}"))
}
