//! What each platform's `stat` says about a file that was rewritten in place:
//! printed, then asserted, so a landing's staging rests on a stamp that moves.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::time::Duration;

struct Stamps {
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    created: Option<std::time::SystemTime>,
    #[cfg(target_os = "macos")]
    birth: (i64, i64),
}

fn stamps(path: &Path) -> Stamps {
    let meta = std::fs::symlink_metadata(path).unwrap();
    Stamps {
        size: meta.len(),
        mtime: (meta.mtime(), meta.mtime_nsec()),
        ctime: (meta.ctime(), meta.ctime_nsec()),
        created: meta.created().ok(),
        #[cfg(target_os = "macos")]
        birth: {
            use std::os::macos::fs::MetadataExt as _;
            (meta.st_birthtime(), meta.st_birthtime_nsec())
        },
    }
}

fn show(label: &str, s: &Stamps) {
    #[allow(clippy::print_stdout)] // a probe whose output is the evidence
    {
        println!(
            "{label}: size={} mtime={:?} ctime={:?} created={:?}",
            s.size, s.mtime, s.ctime, s.created
        );
        #[cfg(target_os = "macos")]
        println!("{label}: birth={:?}", s.birth);
    }
    let _ = label;
}

#[test]
fn probe() {
    println!(
        "os={} arch={}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tracked");
    std::fs::write(&file, "one\n").unwrap();
    let reference = dir.path().join("reference");
    std::fs::copy(&file, &reference).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    let before = stamps(&file);
    show("before", &before);
    let restored = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::fs::write(&file, "two\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(restored)
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let after = stamps(&file);
    show("after", &after);
    println!("ctime moved: {}", before.ctime != after.ctime);
    println!("size same: {}", before.size == after.size);
    println!("mtime same: {}", before.mtime == after.mtime);
    println!("created same: {}", before.created == after.created);
    assert_ne!(before.ctime, after.ctime, "ctime did not move");
}
