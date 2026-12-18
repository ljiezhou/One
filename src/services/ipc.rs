use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, bounded};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::persistence;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    ListProjects {
        #[serde(default)]
        include_archived: bool,
    },
    ReadTerminal {
        session_id: Option<String>,
        terminal_id: Option<String>,
        #[serde(default = "default_read_lines")]
        lines: usize,
    },
    SendInput {
        session_id: Option<String>,
        terminal_id: Option<String>,
        text: String,
        #[serde(default = "default_true")]
        enter: bool,
    },
    OpenPath {
        path: String,
    },
    SubscribeEvents,
}

fn default_read_lines() -> usize {
    80
}

fn default_true() -> bool {
    true
}

pub struct IpcEnvelope {
    pub request: IpcRequest,
    pub reply: Sender<Value>,
}

/// Shared event broadcaster + lifecycle guard for the local Unix Domain Socket server.
/// Dropping `IpcServer` cleans up the socket file on disk.
pub struct IpcServer {
    socket_path: PathBuf,
    subscribers: Arc<Mutex<Vec<UnixStream>>>,
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

pub fn default_socket_path() -> PathBuf {
    persistence::app_data_dir().join("one.sock")
}

impl IpcServer {
    /// Start listening on `socket_path` in a background thread.
    /// Returns `(server_handle, request_receiver)`.
    pub fn start(socket_path: PathBuf) -> std::io::Result<(Self, Receiver<IpcEnvelope>)> {
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if socket_path.exists() {
            // Remove stale socket file from a previous run
            let _ = fs::remove_file(&socket_path);
        }

        let listener = UnixListener::bind(&socket_path)?;
        let (req_tx, req_rx) = bounded::<IpcEnvelope>(128);
        let subscribers: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
        let subs_for_accept = subscribers.clone();
        let sock_display = socket_path.to_string_lossy().into_owned();

        std::thread::Builder::new()
            .name("one-ipc-listener".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else {
                        break;
                    };
                    let tx = req_tx.clone();
                    let subs = subs_for_accept.clone();
                    let sock = sock_display.clone();
                    let _ = std::thread::Builder::new()
                        .name("one-ipc-client".into())
                        .spawn(move || {
                            handle_client(stream, tx, subs, &sock);
                        });
                }
            })?;

        Ok((
            Self {
                socket_path,
                subscribers,
            },
            req_rx,
        ))
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Broadcast an NDJSON event to all connected `subscribe_events` clients.
    pub fn broadcast_event(&self, event: Value) {
        let Ok(mut payload) = serde_json::to_string(&event) else {
            return;
        };
        payload.push('\n');
        let bytes = payload.as_bytes();

        let mut subs = self.subscribers.lock();
        subs.retain_mut(|stream| stream.write_all(bytes).is_ok() && stream.flush().is_ok());
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn handle_client(
    mut stream: UnixStream,
    req_tx: Sender<IpcEnvelope>,
    subscribers: Arc<Mutex<Vec<UnixStream>>>,
    socket_path_str: &str,
) {
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req = match serde_json::from_str::<IpcRequest>(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let _ = write_json_line(
                    &mut stream,
                    &json!({
                        "ok": false,
                        "error": format!("invalid request JSON: {}", e),
                    }),
                );
                continue;
            }
        };

        match req {
            IpcRequest::Ping => {
                let _ = write_json_line(
                    &mut stream,
                    &json!({
                        "ok": true,
                        "app": "One",
                        "version": env!("CARGO_PKG_VERSION"),
                        "socket": socket_path_str,
                    }),
                );
            }
            IpcRequest::SubscribeEvents => {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                if let Ok(sub_stream) = stream.try_clone() {
                    subscribers.lock().push(sub_stream);
                }
                let _ = write_json_line(
                    &mut stream,
                    &json!({
                        "ok": true,
                        "subscribed": true,
                    }),
                );
                // Keep socket alive under `subscribers`; stop reading further commands on this stream.
                return;
            }
            other => {
                let (reply_tx, reply_rx) = bounded::<Value>(1);
                if req_tx
                    .send(IpcEnvelope {
                        request: other,
                        reply: reply_tx,
                    })
                    .is_err()
                {
                    let _ = write_json_line(
                        &mut stream,
                        &json!({ "ok": false, "error": "One UI thread unavailable" }),
                    );
                    break;
                }
                let resp = match reply_rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(v) => v,
                    Err(_) => json!({ "ok": false, "error": "request timed out" }),
                };
                if write_json_line(&mut stream, &resp).is_err() {
                    break;
                }
            }
        }
    }
}

fn write_json_line(stream: &mut UnixStream, value: &Value) -> std::io::Result<()> {
    let mut s = serde_json::to_string(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    s.push('\n');
    stream.write_all(s.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_server_handles_ping_invalid_json_and_event_broadcast() {
        let sock_path = std::env::temp_dir().join(format!(
            "one_ipc_test_{}.sock",
            uuid::Uuid::new_v4()
        ));
        let (server, _rx) = IpcServer::start(sock_path.clone()).unwrap();

        // 1. Ping + invalid JSON over normal request connection
        let mut client = UnixStream::connect(&sock_path).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        client.write_all(b"{\"cmd\":\"ping\"}\n").unwrap();
        client.flush().unwrap();

        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut resp = String::new();
        reader.read_line(&mut resp).unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["app"], "One");

        client.write_all(b"{bad json}\n").unwrap();
        client.flush().unwrap();
        resp.clear();
        reader.read_line(&mut resp).unwrap();
        let err_v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(err_v["ok"], false);

        // 2. Event subscription + broadcast
        let mut sub_client = UnixStream::connect(&sock_path).unwrap();
        sub_client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        sub_client
            .write_all(b"{\"cmd\":\"subscribe_events\"}\n")
            .unwrap();
        sub_client.flush().unwrap();

        let mut sub_reader = BufReader::new(sub_client);
        let mut ack = String::new();
        sub_reader.read_line(&mut ack).unwrap();
        let ack_v: Value = serde_json::from_str(&ack).unwrap();
        assert_eq!(ack_v["subscribed"], true);

        server.broadcast_event(json!({ "event": "ai_attention", "project": "Demo" }));
        let mut evt = String::new();
        sub_reader.read_line(&mut evt).unwrap();
        let evt_v: Value = serde_json::from_str(&evt).unwrap();
        assert_eq!(evt_v["event"], "ai_attention");
        assert_eq!(evt_v["project"], "Demo");

        drop(server);
        assert!(!sock_path.exists());
    }
}
