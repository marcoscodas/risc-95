//! Reads configured files once at start so the first launch of a big app is warm.

use std::{
    fs::{self, File},
    io::Read,
    os::fd::AsRawFd,
    path::Path,
    time::Instant,
};

use tracing::{debug, info, warn};

const IOPRIO_WHO_PROCESS: libc::c_long = 1;
const IOPRIO_CLASS_IDLE: libc::c_long = 3;
const IOPRIO_CLASS_SHIFT: libc::c_long = 13;

/// Starts the preload thread. It does nothing for an empty list.
pub fn start(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new().name("preload".into()).spawn(move || {
        lower_priority();
        run(&paths);
    });
    if let Err(err) = spawned {
        warn!(%err, "preload thread failed to start");
    }
}

/// Lowers CPU and disk priority of the calling thread only.
fn lower_priority() {
    // Safety: plain syscalls on the calling thread, no pointers involved.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        if libc::setpriority(libc::PRIO_PROCESS, tid, 19) != 0 {
            warn!("preload: setpriority failed");
        }
        if libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, 0, IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT) != 0 {
            warn!("preload: ioprio_set failed");
        }
    }
}

fn run(paths: &[String]) {
    let started = Instant::now();
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    for p in paths {
        read_tree(Path::new(p), &mut buf, &mut bytes, &mut files);
    }
    let ms = started.elapsed().as_millis();
    info!(files, mb = format_args!("{:.1}", bytes as f64 / 1_048_576.0), ms = ms as u64, "preload done");
}

fn read_tree(path: &Path, buf: &mut [u8], bytes: &mut u64, files: &mut u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        debug!(path = %path.display(), "preload: missing");
        return;
    };
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(path) else { return };
        for e in entries.flatten() {
            read_tree(&e.path(), buf, bytes, files);
        }
    } else if meta.is_file() {
        *bytes += read_file(path, buf);
        *files += 1;
    }
}

fn read_file(path: &Path, buf: &mut [u8]) -> u64 {
    let Ok(mut file) = File::open(path) else { return 0 };
    // Safety: the fd is open for the duration of the call.
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL);
    }
    let mut total = 0u64;
    while let Ok(n) = file.read(buf) {
        if n == 0 {
            break;
        }
        total += n as u64;
    }
    total
}
