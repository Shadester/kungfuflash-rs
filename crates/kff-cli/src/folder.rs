//! A folder of the computer, for `kff serve`.

use kff_core::serve::Folder;
use kff_core::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub struct Dir(PathBuf);

impl Dir {
    pub fn open(path: &Path) -> Result<Self> {
        let error = |e| Error::Io(format!("cannot read {}: {e}", path.display()));
        fs::read_dir(path).map_err(error)?;
        path.canonicalize().map(Dir).map_err(error)
    }
}

impl Folder for Dir {
    fn title(&self) -> String {
        crate::file_name(&self.0)
    }

    async fn list(&self) -> Result<Vec<(String, u64)>> {
        let error = |e: std::io::Error| Error::Io(e.to_string());
        let mut found = Vec::new();
        for file in fs::read_dir(&self.0).map_err(error)? {
            let path = file.map_err(error)?.path();
            // Not for a broken link, or one that was just deleted.
            if let Ok(meta) = fs::metadata(&path) {
                if meta.is_file() {
                    found.push((crate::file_name(&path), meta.len()));
                }
            }
        }
        Ok(found)
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>> {
        crate::read_file(&self.0.join(name))
    }

    async fn write(&self, name: &str, data: &[u8]) -> Result<()> {
        crate::write_file(&self.0.join(name), data)
    }
}

#[test]
fn a_folder() {
    let path = std::env::temp_dir().join(format!("kff-serve-test-{}", std::process::id()));
    fs::create_dir_all(path.join("sub.prg")).unwrap();
    let dir = Dir::open(&path).unwrap();
    kff_core::block_on(dir.write("a.prg", &[1, 2, 3])).unwrap();
    let files = kff_core::block_on(dir.list()).unwrap();
    assert_eq!(files, [("a.prg".to_string(), 3)]); // not the folder in it
    assert_eq!(kff_core::block_on(dir.read("a.prg")).unwrap(), [1, 2, 3]);
    fs::remove_dir_all(&path).unwrap();
    assert!(Dir::open(&path).is_err());
}
