//! 内容寻址的本地源码缓存。
//!
//! 缓存键 = project_id + revision + file_path 的 SHA-256，
//! 存储布局：cache/<hash 前 2 位>/<hash>.content，
//! 相同内容在不同任务、不同版本之间自动复用。

use cat_core::{CatError, CatResult, content_hash};
use std::path::PathBuf;

pub struct ContentCache {
    root: PathBuf,
}

impl ContentCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn cache_path(&self, key_material: &str) -> PathBuf {
        let hash = content_hash(key_material.as_bytes());
        let dir = self.root.join(&hash[..2.min(hash.len())]);
        dir.join(format!("{hash}.content"))
    }

    pub async fn get(&self, project_id: &str, revision: &str, path: &str) -> CatResult<String> {
        let file = self.cache_path(&format!("{project_id}:{revision}:{path}"));
        let bytes = tokio::fs::read(&file)
            .await
            .map_err(|_| CatError::SourceNotFound(path.to_string()))?;
        String::from_utf8(bytes)
            .map_err(|_| CatError::Storage(format!("cached content is not utf-8: {path}")))
    }

    pub async fn put(
        &self,
        project_id: &str,
        revision: &str,
        path: &str,
        content: &str,
    ) -> CatResult<()> {
        let file = self.cache_path(&format!("{project_id}:{revision}:{path}"));
        if file.is_file() {
            return Ok(());
        }
        if let Some(parent) = file.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&file, content).await?;
        Ok(())
    }

    pub async fn contains(&self, project_id: &str, revision: &str, path: &str) -> bool {
        self
            .cache_path(&format!("{project_id}:{revision}:{path}"))
            .is_file()
    }
}
