use std::os::unix::fs::symlink;
use std::time::Duration;

use wedroid_adb::{AdbClient, AdbError};

fn test_client(dir: &tempfile::TempDir, scenario: &str) -> AdbClient {
    let script = dir.path().join(scenario);
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-adb.sh");
    symlink(fixture, &script).unwrap();
    AdbClient::for_local_port(5588).with_binary(script.to_str().unwrap())
}

#[tokio::test]
async fn requires_completed_boot_on_the_selected_device() {
    let dir = tempfile::tempdir().unwrap();
    let client = test_client(&dir, "ready");
    client.wait_for_boot(Duration::from_secs(3)).await.unwrap();
}

#[tokio::test]
async fn a_transport_connection_is_not_a_boot_signal() {
    let dir = tempfile::tempdir().unwrap();
    let client = test_client(&dir, "booting");
    assert!(matches!(
        client.wait_for_boot(Duration::from_millis(250)).await,
        Err(AdbError::Timeout)
    ));
}

#[tokio::test]
async fn missing_adb_is_reported_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let client = AdbClient::for_local_port(5588)
        .with_binary(dir.path().join("missing").display().to_string());
    assert!(matches!(
        client.wait_for_boot(Duration::from_secs(2)).await,
        Err(AdbError::NotFound)
    ));
}

#[tokio::test]
async fn waits_for_the_property_after_adb_connects() {
    let dir = tempfile::tempdir().unwrap();
    let client = test_client(&dir, "delayed");
    client.wait_for_boot(Duration::from_secs(5)).await.unwrap();
    assert!(dir.path().join("delayed.first").exists());
}

#[tokio::test]
async fn a_stalled_adb_process_is_bounded_by_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let client = test_client(&dir, "stalled");
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        client.wait_for_boot(Duration::from_millis(250)),
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(AdbError::Timeout)));
}

#[tokio::test]
async fn a_negative_connection_message_never_reports_ready() {
    let dir = tempfile::tempdir().unwrap();
    let client = test_client(&dir, "disconnected");
    assert!(matches!(
        client.wait_for_boot(Duration::from_millis(250)).await,
        Err(AdbError::Timeout)
    ));
}
