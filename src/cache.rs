//! Simple on-disk cache for AI responses, keyed by a hash of the prompt.
//! Makes reruns and resumes cheap.

use std::path::{Path, PathBuf};

use crate::util::short_hash;

pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(project_root: &Path) -> Self {
        let base = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("rebuild")
            .join(short_hash(&project_root.display().to_string()));
        Self { dir: base }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(format!("{}.txt", key))).ok()
    }

    pub fn put(&self, key: &str, value: &str) {
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(&self.dir)?;
            std::fs::write(self.dir.join(format!("{}.txt", key)), value)
        })();
        if let Err(err) = result {
            eprintln!("warning: could not write cache: {err}");
        }
    }
}
