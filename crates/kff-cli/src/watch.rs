//! Notices when a file was rebuilt.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How long a file must stay the same, so that a build in progress is not read.
const SETTLE: Duration = Duration::from_millis(300);

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub struct Watch {
    path: PathBuf,
    used: Stamp,
    seen: Stamp,
    since: Instant,
}

impl Watch {
    pub fn new(path: &Path) -> Self {
        let now = stamp(path);
        Watch {
            path: path.to_path_buf(),
            used: now,
            seen: now,
            since: Instant::now(),
        }
    }

    /// Call before reading the file, so that a change during the read counts.
    pub fn mark_used(&mut self) {
        self.used = stamp(&self.path);
    }

    /// True once the file exists, differs from the used one and has settled.
    pub fn changed(&mut self) -> bool {
        let now = stamp(&self.path);
        if now != self.seen {
            self.seen = now;
            self.since = Instant::now();
        }
        now.is_some() && now != self.used && self.since.elapsed() >= SETTLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    #[test]
    fn reports_a_settled_change_once() {
        let path = std::env::temp_dir().join(format!("kff-watch-{}.prg", std::process::id()));
        fs::write(&path, b"one").unwrap();
        let mut watch = Watch::new(&path);
        assert!(!watch.changed());

        // Linkers may delete the file first; that alone is not a new build.
        fs::remove_file(&path).unwrap();
        assert!(!watch.changed());
        sleep(SETTLE);
        assert!(!watch.changed());

        fs::write(&path, b"three").unwrap();
        assert!(!watch.changed(), "must settle first");
        sleep(SETTLE);
        assert!(watch.changed());

        watch.mark_used();
        assert!(!watch.changed());
        fs::remove_file(&path).unwrap();
    }
}
