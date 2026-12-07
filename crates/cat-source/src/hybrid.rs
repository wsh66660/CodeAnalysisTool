//! HybridSourceResolver：本地优先，缺失时回退远程，远程结果写入缓存。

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
}

#[async_trait::async_trait]
impl SourceResolver for HybridSourceResolver {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile> {
        // 1. 本地工作区
        if let Ok(file) = self.local.resolve(request.clone()).await {
            return Ok(file);
        }
        // 2. 本地缓存
        if let Ok(file) = self.resolve_cached(&request).await {
            return Ok(file);
        }
        // 3. 远程获取并写缓存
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
