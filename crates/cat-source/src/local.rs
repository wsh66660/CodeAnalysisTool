//! LocalSourceResolver：直接读取本地工作区文件并计算 SHA-256。

use crate::resolver::{SourceFile, SourceRequest, SourceResolver};
use cat_core::{CatError, CatResult, content_hash};
use std::path::{Path, PathBuf};

pub struct LocalSourceResolver {
    /// 本地工作区根目录。
    root: PathBuf,
}

impl LocalSourceResolver {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 防路径穿越：解析后的路径必须仍在 root 内。
    fn safe_path(&self, relative: &str) -> CatResult<PathBuf> {
        let joined = self.root.join(relative);
        let canonical = joined
            .canonicalize()
            .map_err(|_| CatError::SourceNotFound(relative.to_string()))?;
        let root_canonical = self.root.canonicalize()?;
        if !canonical.starts_with(&root_canonical) {
            return Err(CatError::SourceNotFound(relative.to_string()));
        }
        Ok(canonical)
    }
}

#[async_trait::async_trait]
impl SourceResolver for LocalSourceResolver {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile> {
        let path = self.safe_path(&request.path)?;
        let bytes = tokio::fs::read(&path).await?;
        let content = String::from_utf8_lossy(&bytes).into_owned();
        let hash = content_hash(bytes.as_slice());
        Ok(SourceFile {
            content_hash: format!("sha256:{hash}"),
            size: bytes.len() as u64,
            content,
            project_id: request.project_id,
            revision: request.revision,
            path: request.path,
        })
    }

    async fn resolve_batch(
        &self,
        requests: Vec<SourceRequest>,
    ) -> CatResult<Vec<SourceFile>> {
        let mut files = Vec::with_capacity(requests.len());
        for request in requests {
            if let Ok(file) = self.resolve(request).await {
                files.push(file);
            }
        }
        Ok(files)
    }
}

/// 递归枚举工作区下指定扩展名的文件（返回相对路径，使用 '/' 分隔）。
pub async fn collect_files(root: &Path, extension: &str) -> CatResult<Vec<String>> {
    let mut result = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries = tokio::fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .map(|ext| ext == extension)
                .unwrap_or(false)
            {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| CatError::SourceNotFound(path.display().to_string()))?
                    .to_string_lossy()
                    .replace('\\', "/");
                result.push(rel);
            }
        }
    }
    Ok(result)
}
