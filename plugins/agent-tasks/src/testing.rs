//! What several tests need.

use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU32, Ordering},
};

/// A new empty folder for one test.
pub fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = env::temp_dir().join(format!("mainlib-agents-{}-{next}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Closes a server and waits until nothing answers there. A program that another test starts
/// at this moment can hold the port a little longer.
pub fn close(server: std::net::TcpListener) {
    use std::{
        net::TcpStream,
        thread,
        time::{Duration, Instant},
    };
    let at = server.local_addr().unwrap();
    drop(server);
    let until = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(at).is_ok() {
        assert!(Instant::now() < until, "{at} still answers");
        thread::sleep(Duration::from_millis(10));
    }
}
