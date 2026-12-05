//! End-to-end test: the real agent binary against a local AF_VSOCK listener.
//!
//! Skips when the sandbox has no working vsock loopback (most dev sandboxes
//! and CI containers); the full-device coverage lives in molly-vm's QEMU
//! suite, which boots the actual guest.
mod support;

use std::time::Duration;

use minimal_vm_liveness_protocol as protocol;
use support::FakeHost;

#[tokio::test(flavor = "multi_thread")]
async fn reports_status_until_killed() {
  simple_test_logging::init();
  if !support::vsock_loopback_works() {
    eprintln!("skipping: AF_VSOCK loopback not usable in this sandbox");
    return;
  }

  let (listener, host) = FakeHost::bind().expect("binding fake host");
  let binary = env!("CARGO_BIN_EXE_minimal-vm-liveness-agent");
  let port = host.port.to_string();
  let mut child = tokio::process::Command::new(binary)
    .arg("--host-cid")
    .arg("1") // loopback dials the local CID, not the real host (2)
    .arg("--port")
    .arg(&port)
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .expect("spawning the liveness agent");

  let (stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
    .await
    .expect("agent never connected")
    .expect("accepting the agent's connection");
  let mut rx = protocol::io::Rx::new(stream);

  let first = tokio::time::timeout(Duration::from_secs(5), rx.recv())
    .await
    .expect("no first report")
    .expect("reading first report")
    .expect("first report should be valid");
  assert!(first.cpu_percent >= 0.0 && first.cpu_percent <= 100.0);
  assert!(first.memory.total > 0);
  assert!(first.swap.used <= first.swap.total);
  assert!(
    first.disks.iter().any(|d| d.mount_point == "/"),
    "the root filesystem must be reported"
  );
  // The real agent reports its clock: within the report's latency of the
  // host's (the agent runs on this host).
  let now = first.now_ms.expect("the report carries the guest clock");
  let after = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .expect("the test host's clock is past the epoch")
    .as_millis() as u64;
  assert!(now <= after, "{now} vs {after}");
  assert!(after - now < 5000, "{now} vs {after}");

  child.kill().await.expect("killing the agent");
  let _ = child.wait().await;
}
