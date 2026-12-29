//! WeDroid's asynchronous ADB client.
//!
//! Wraps the `adb` binary as a subprocess (same approach as Android
//! Studio): TCP connection to the guest, APK installation, foreground
//! package detection and arbitrary shell.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    #[error("adb binary not found (install android-tools)")]
    NotFound,
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("adb failed: {0}")]
    Failed(String),
    #[error("timed out waiting for the device")]
    Timeout,
}

/// Connection to a device via `adb -s 127.0.0.1:<port>`.
#[derive(Debug, Clone)]
pub struct AdbClient {
    adb: String,
    serial: String,
}

impl AdbClient {
    /// Client for the guest exposed at `127.0.0.1:port` (QEMU hostfwd).
    pub fn for_local_port(port: u16) -> Self {
        Self {
            adb: "adb".into(),
            serial: format!("127.0.0.1:{port}"),
        }
    }

    /// Overrides the adb binary path (e.g. bundled in the Flatpak).
    pub fn with_binary(mut self, path: impl Into<String>) -> Self {
        self.adb = path.into();
        self
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    async fn run(&self, args: &[&str]) -> Result<String, AdbError> {
        let output = Command::new(&self.adb)
            .args(args)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    AdbError::NotFound
                } else {
                    AdbError::Io(e)
                }
            })?;
        if !output.status.success() {
            return Err(AdbError::Failed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    async fn run_on_device(&self, args: &[&str]) -> Result<String, AdbError> {
        let mut full = vec!["-s", self.serial.as_str()];
        full.extend_from_slice(args);
        self.run(&full).await
    }

    /// `adb connect`, retried until the guest adbd responds.
    pub async fn connect(&self, timeout: Duration) -> Result<(), AdbError> {
        tokio::time::timeout(timeout, async {
            loop {
                match self.run(&["connect", &self.serial]).await {
                    Ok(out)
                        if out.lines().any(|line| {
                            line.strip_prefix("already ")
                                .unwrap_or(line)
                                .strip_prefix("connected to ")
                                == Some(self.serial())
                        }) =>
                    {
                        return Ok(())
                    }
                    Ok(_) | Err(AdbError::Failed(_)) => {}
                    Err(error) => return Err(error),
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
        .await
        .map_err(|_| AdbError::Timeout)?
    }

    /// ADB can be available while Android is still starting or in recovery.
    pub async fn wait_for_boot(&self, timeout: Duration) -> Result<(), AdbError> {
        tokio::time::timeout(timeout, async {
            self.connect(timeout).await?;
            loop {
                match self
                    .run_on_device(&["shell", "getprop", "sys.boot_completed"])
                    .await
                {
                    Ok(value) if value.trim() == "1" => return Ok(()),
                    Ok(_) => {}
                    Err(AdbError::Failed(_)) => self.connect(timeout).await?,
                    Err(error) => return Err(error),
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
        .await
        .map_err(|_| AdbError::Timeout)?
    }

    pub async fn disconnect(&self) {
        let _ = self.run(&["disconnect", &self.serial]).await;
    }

    /// Installs an APK (`adb install -r -g`): replaces an existing app
    /// and grants runtime permissions — handy for games.
    pub async fn install_apk(&self, apk: &Path) -> Result<(), AdbError> {
        let path = apk.to_string_lossy();
        let out = self.run_on_device(&["install", "-r", "-g", &path]).await?;
        if out.contains("Success") {
            Ok(())
        } else {
            Err(AdbError::Failed(out.trim().to_string()))
        }
    }

    /// Package of the foreground activity (for automatic profile switching).
    pub async fn foreground_package(&self) -> Result<Option<String>, AdbError> {
        let out = self
            .run_on_device(&["shell", "dumpsys", "activity", "activities"])
            .await?;
        Ok(parse_foreground_package(&out))
    }

    /// Lists installed third-party packages (for the Library).
    pub async fn list_packages(&self) -> Result<Vec<String>, AdbError> {
        let out = self
            .run_on_device(&["shell", "pm", "list", "packages", "-3"])
            .await?;
        Ok(out
            .lines()
            .filter_map(|l| l.strip_prefix("package:"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect())
    }

    /// Launches a package's main activity.
    pub async fn launch_package(&self, package: &str) -> Result<(), AdbError> {
        self.run_on_device(&[
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ])
        .await
        .map(|_| ())
    }

    /// Arbitrary shell command.
    pub async fn shell(&self, command: &str) -> Result<String, AdbError> {
        self.run_on_device(&["shell", command]).await
    }
}

/// Extracts the focused package from `dumpsys activity activities` output.
///
/// Looks for `mResumedActivity`/`topResumedActivity`, formatted as:
/// `... u0 com.example.game/.MainActivity t42}`.
pub fn parse_foreground_package(dumpsys: &str) -> Option<String> {
    for line in dumpsys.lines() {
        let line = line.trim();
        if line.starts_with("mResumedActivity")
            || line.starts_with("topResumedActivity")
            || line.starts_with("mFocusedActivity")
        {
            for token in line.split_whitespace() {
                if let Some((pkg, _activity)) = token.split_once('/') {
                    if pkg.contains('.') && !pkg.contains('{') {
                        return Some(pkg.to_string());
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_resumed_activity() {
        let out = r#"
  ResumedActivity: ActivityRecord{abc123 u0 com.android.launcher3/.Launcher t7}
    mResumedActivity: ActivityRecord{1a2b3c u0 com.example.arenanova/.UnityPlayerActivity t42}
"#;
        assert_eq!(
            parse_foreground_package(out).as_deref(),
            Some("com.example.arenanova")
        );
    }

    #[test]
    fn parses_top_resumed_activity_android13() {
        let out = "  topResumedActivity=ActivityRecord{77f u0 org.mozilla.fenix/.HomeActivity t12}";
        assert_eq!(
            parse_foreground_package(out).as_deref(),
            Some("org.mozilla.fenix")
        );
    }

    #[test]
    fn no_match_returns_none() {
        assert_eq!(parse_foreground_package("nothing relevant here"), None);
    }
}
