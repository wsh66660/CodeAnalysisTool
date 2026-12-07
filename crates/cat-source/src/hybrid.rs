//! HybridSourceResolver：本地优先，缺失时回退远程，远程结果写入缓存。
//!
//! 批量获取策略：先逐个尝试本地（工作区 + 缓存），把仍然缺失的文件
//! 汇聚后走一次远程批量接口，避免大量 HTTP 请求。

use crate::cache::ContentCache;
use crate::local::LocalSourceResolver;
use crate::remote::RemoteSourceResolver;
use crate::resolver::{SourceFile, SourceRequest, SourceResolver};
use cat_core::CatResult;
use std::path::PathBuf;

pub struct HybridSourceResolver {
    local: LocalSourceResolver,
    remote: Option<RemoteSourceResolver>,
    cache: ContentCache,
}

impl HybridSourceResolver {
    pub fn new(
        workspace_root: impl Into<PathBuf>,
        cache_root: impl Into<PathBuf>,
        remote: Option<RemoteSourceResolver>,
    ) -> Self {
        Self {
            local: LocalSourceResolver::new(workspace_root),
            remote,
            cache: ContentCache::new(cache_root),
        }
    }

    async fn resolve_cached(&self, request: &SourceRequest) -> CatResult<SourceFile> {
        let content = self
            .cache
            .get(&request.project_id, &request.revision, &request.path)
            .await?;
        let hash = cat_core::content_hash(content.as_bytes());
        Ok(SourceFile {
            content_hash: format!("sha256:{hash}"),
            size: content.len() as u64,
            content,
            project_id: request.project_id.clone(),
            revision: request.revision.clone(),
            path: request.path.clone(),
        })
    }

    async fn resolve_one(&self, request: &SourceRequest) -> CatResult<SourceFile> {
        // 1. 本地工作区：仅允许"不存在"回退；权限/编码/IO 错误直接上抛
        match self.local.resolve(request.clone()).await {
            Ok(file) => return Ok(file),
            Err(cat_core::CatError::SourceNotFound(_)) => {}
            Err(other) => return Err(other),
        }
        // 2. 本地缓存
        match self.resolve_cached(request).await {
            Ok(file) => return Ok(file),
            Err(cat_core::CatError::SourceNotFound(_)) => {}
            Err(other) => return Err(other),
        }
        // 3. 远程单个获取并写缓存
        let remote = self
            .remote
            .as_ref()
            .ok_or_else(|| cat_core::CatError::SourceNotFound(request.path.clone()))?;
        let file = remote.resolve(request.clone()).await?;
        self.cache
            .put(&file.project_id, &file.revision, &file.path, &file.content)
            .await?;
        Ok(file)
    }
}

#[async_trait::async_trait]
impl SourceResolver for HybridSourceResolver {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile> {
        self.resolve_one(&request).await
    }

    async fn resolve_batch(&self, requests: Vec<SourceRequest>) -> CatResult<Vec<SourceFile>> {
        let mut files = Vec::with_capacity(requests.len());
        let mut missing: Vec<SourceRequest> = Vec::new();

        // 1. 逐个尝试本地（工作区 + 缓存）
        // 权限/编码/IO 等硬错误直接上抛，不得静默吞掉
        for request in &requests {
            let local_result = match self.local.resolve(request.clone()).await {
                Ok(file) => Some(file),
                Err(cat_core::CatError::SourceNotFound(_)) => None,
                Err(other) => return Err(other),
            };
            let cached_result = match self.resolve_cached(request).await {
                Ok(file) => Some(file),
                Err(cat_core::CatError::SourceNotFound(_)) => None,
                Err(other) => return Err(other),
            };
            match local_result.or(cached_result) {
                Some(file) => files.push(file),
                None => missing.push(request.clone()),
            }
        }

        // 2. 汇聚缺失文件，走一次远程批量请求
        if !missing.is_empty() {
            let remote = self
                .remote
                .as_ref()
                .ok_or_else(|| cat_core::CatError::SourceNotFound(missing[0].path.clone()))?;
            let batch = remote.fetch_batch(&missing).await?;
            for file in batch.files {
                self.cache
                    .put(&file.project_id, &file.revision, &file.path, &file.content)
                    .await?;
                files.push(file);
            }
            for path in &batch.missing {
                tracing::warn!(path, "remote file missing");
            }
            for failed in &batch.failed {
                tracing::warn!(path = %failed.path, error = %failed.message, "remote file failed");
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 非 UTF-8 文件的本地硬错误必须上抛，而不是静默回退到远程。
    #[tokio::test]
    async fn hard_local_error_propagates() {
        let dir = std::env::temp_dir().join("cat-source-hybrid-test");
        tokio::fs::create_dir_all(&dir).await.unwrap();
        tokio::fs::write(dir.join("Bad.java"), [0x25, 0xE2, 0x82, 0xFF])
            .await
            .unwrap();

        let resolver = HybridSourceResolver::new(&dir, &dir, None);
        let result = resolver
            .resolve(SourceRequest {
                project_id: "t".into(),
                revision: "t".into(),
                path: "Bad.java".into(),
            })
            .await;

        match result {
            Err(cat_core::CatError::Config(msg)) => {
                assert!(msg.contains("not valid utf-8"), "应为编码错误：{msg}");
            }
            other => panic!("非 UTF-8 错误应上抛，实际: {other:?}"),
        }
        tokio::fs::remove_dir_all(&dir).await.unwrap();
    }

    /// 文件不存在才允许回退（无远程时最终报 SourceNotFound）。
    #[tokio::test]
    async fn missing_file_falls_back_and_reports() {
        let dir = std::env::temp_dir().join("cat-source-hybrid-missing");
        tokio::fs::create_dir_all(&dir).await.unwrap();

        let resolver = HybridSourceResolver::new(&dir, &dir, None);
        let result = resolver
            .resolve(SourceRequest {
                project_id: "t".into(),
                revision: "t".into(),
                path: "Absent.java".into(),
            })
            .await;

        assert!(matches!(result, Err(cat_core::CatError::SourceNotFound(_))));
        tokio::fs::remove_dir_all(&dir).await.unwrap();
    }
}
