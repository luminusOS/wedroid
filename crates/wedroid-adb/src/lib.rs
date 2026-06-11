//! Cliente ADB assíncrono do WeDroid.
//!
//! Encapsula o binário `adb` como subprocesso (mesma abordagem do
//! Android Studio): conexão TCP ao convidado, instalação de APKs,
//! detecção do pacote em primeiro plano e shell arbitrário.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    #[error("binário adb não encontrado (instale android-tools)")]
    NotFound,
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("adb falhou: {0}")]
    Failed(String),
    #[error("tempo esgotado aguardando o dispositivo")]
    Timeout,
}

/// Conexão com um dispositivo via `adb -s 127.0.0.1:<porta>`.
#[derive(Debug, Clone)]
pub struct AdbClient {
    adb: String,
    serial: String,
}

impl AdbClient {
    /// Cliente para o convidado exposto em `127.0.0.1:port` (hostfwd do QEMU).
    pub fn for_local_port(port: u16) -> Self {
        Self {
            adb: "adb".into(),
            serial: format!("127.0.0.1:{port}"),
        }
    }

    /// Substitui o caminho do binário adb (ex.: embutido no Flatpak).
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

    /// `adb connect`, repetido até o adbd do convidado responder.
    pub async fn connect(&self, timeout: Duration) -> Result<(), AdbError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let out = self
                .run(&["connect", &self.serial])
                .await
                .unwrap_or_default();
            if out.contains("connected") {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AdbError::Timeout);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    pub async fn disconnect(&self) {
        let _ = self.run(&["disconnect", &self.serial]).await;
    }

    /// Instala um APK (`adb install -r -g`): atualiza se existir e
    /// concede permissões de runtime — útil para jogos.
    pub async fn install_apk(&self, apk: &Path) -> Result<(), AdbError> {
        let path = apk.to_string_lossy();
        let out = self.run_on_device(&["install", "-r", "-g", &path]).await?;
        if out.contains("Success") {
            Ok(())
        } else {
            Err(AdbError::Failed(out.trim().to_string()))
        }
    }

    /// Pacote da atividade em primeiro plano (para troca automática de perfil).
    pub async fn foreground_package(&self) -> Result<Option<String>, AdbError> {
        let out = self
            .run_on_device(&["shell", "dumpsys", "activity", "activities"])
            .await?;
        Ok(parse_foreground_package(&out))
    }

    /// Lista pacotes de terceiros instalados (para a Biblioteca).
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

    /// Inicia a atividade principal de um pacote.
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

    /// Comando shell arbitrário.
    pub async fn shell(&self, command: &str) -> Result<String, AdbError> {
        self.run_on_device(&["shell", command]).await
    }
}

/// Extrai o pacote em foco da saída de `dumpsys activity activities`.
///
/// Procura por `mResumedActivity`/`topResumedActivity`, formato:
/// `... u0 com.exemplo.jogo/.MainActivity t42}`.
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
        assert_eq!(parse_foreground_package("nada relevante aqui"), None);
    }
}
