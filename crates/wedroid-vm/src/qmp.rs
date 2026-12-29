use std::path::Path;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::VmError;

/// Minimal QMP client over a Unix socket.
///
/// Performs the handshake (`qmp_capabilities`) on connect and exposes
/// `execute` for arbitrary commands. Asynchronous events are ignored.
pub struct QmpClient {
    reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
}

impl QmpClient {
    pub async fn connect(socket: &Path) -> Result<Self, VmError> {
        let stream = UnixStream::connect(socket).await?;
        let (read, writer) = stream.into_split();
        let mut client = Self {
            reader: BufReader::new(read),
            writer,
        };

        // Server greeting: {"QMP": {...}}
        let greeting = client.read_message().await?;
        if greeting.get("QMP").is_none() {
            return Err(VmError::Qmp(format!("unexpected greeting: {greeting}")));
        }
        client.execute("qmp_capabilities", None).await?;
        Ok(client)
    }

    async fn read_message(&mut self) -> Result<Value, VmError> {
        loop {
            let mut line = String::new();
            let n = self.reader.read_line(&mut line).await?;
            if n == 0 {
                return Err(VmError::Qmp("connection closed".into()));
            }
            let value: Value =
                serde_json::from_str(line.trim()).map_err(|e| VmError::Qmp(e.to_string()))?;
            // Events carry an "event" key; skip until a reply/greeting.
            if value.get("event").is_none() {
                return Ok(value);
            }
        }
    }

    /// Executes a QMP command and returns its `return` field.
    pub async fn execute(
        &mut self,
        command: &str,
        arguments: Option<Value>,
    ) -> Result<Value, VmError> {
        let mut msg = json!({ "execute": command });
        if let Some(args) = arguments {
            msg["arguments"] = args;
        }
        let mut payload = msg.to_string();
        payload.push('\n');
        self.writer.write_all(payload.as_bytes()).await?;

        let reply = self.read_message().await?;
        if let Some(err) = reply.get("error") {
            return Err(VmError::Qmp(err.to_string()));
        }
        Ok(reply.get("return").cloned().unwrap_or(Value::Null))
    }

    /// Creates an internal qcow2 snapshot (saved state).
    pub async fn save_snapshot(&mut self, tag: &str) -> Result<(), VmError> {
        self.execute(
            "snapshot-save",
            Some(json!({
                "job-id": format!("save-{tag}"),
                "tag": tag,
                "vmstate": "virtio0",
                "devices": ["virtio0"],
            })),
        )
        .await
        .map(|_| ())
    }

    pub async fn system_powerdown(&mut self) -> Result<(), VmError> {
        self.execute("system_powerdown", None).await.map(|_| ())
    }

    pub async fn quit(&mut self) -> Result<(), VmError> {
        self.execute("quit", None).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::UnixListener;

    /// Fake QMP server: sends the greeting, replies empty "return" to all.
    async fn fake_qmp(listener: UnixListener) {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream
            .write_all(b"{\"QMP\": {\"version\": {}, \"capabilities\": []}}\n")
            .await
            .unwrap();
        let mut buf = vec![0u8; 4096];
        loop {
            let n = match stream.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let text = String::from_utf8_lossy(&buf[..n]);
            for line in text.lines() {
                let v: Value = serde_json::from_str(line).unwrap();
                let cmd = v["execute"].as_str().unwrap_or("");
                let reply = if cmd == "query-status" {
                    json!({"return": {"status": "running", "running": true}})
                } else {
                    json!({"return": {}})
                };
                let mut s = reply.to_string();
                s.push('\n');
                stream.write_all(s.as_bytes()).await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn handshake_and_execute() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("qmp.sock");
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("skipping QMP Unix socket test: {err}");
                return;
            }
            Err(err) => panic!("failed to bind QMP test socket at {path:?}: {err}"),
        };
        tokio::spawn(fake_qmp(listener));

        let mut client = QmpClient::connect(&path).await.unwrap();
        let status = client.execute("query-status", None).await.unwrap();
        assert_eq!(status["status"], "running");
    }
}
