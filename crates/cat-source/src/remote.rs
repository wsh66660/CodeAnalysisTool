//! RemoteSourceResolver：请求 Spring Boot Source API 获取源码。
//!
//! 协议对应设计文档 3.5 节：
//! - GET  /api/internal/source/file?projectId=&revision=&path=
//! - POST /api/internal/source/files/batch

use crate::resolver::{SourceFile, SourceRequest, SourceResolver};
use cat_core::{CatError, CatResult};
use reqwest::Client;
use std::time::Duration;

pub struct RemoteSourceResolver {
    base_url: String,
    token: Option<String>,
    client: Client,
    retry_count: u32,
}

impl RemoteSourceResolver {
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build http client");
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            token,
            client,
            retry_count: 3,
        }
    }

    fn add_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(token) => req.bearer_auth(token),
            None => req,
        }
    }

    async fn fetch_one(&self, request: &SourceRequest) -> CatResult<SourceFile> {
        let url = format!("{}/api/internal/source/file", self.base_url);
        let mut last_error = None;
        for _ in 0..=self.retry_count {
            let req = self
                .add_auth(self.client.get(&url))
                .query(&[
                    ("projectId", request.project_id.as_str()),
                    ("revision", request.revision.as_str()),
                    ("path", request.path.as_str()),
                ]);
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body: RemoteFileResponse = resp
                        .json()
                        .await
                        .map_err(|e| CatError::Remote(e.to_string()))?;
                    return Ok(SourceFile {
                        project_id: body.project_id,
                        revision: body.revision,
                        path: body.path,
                        content: body.content,
                        content_hash: body.content_hash,
                        size: body.size,
                    });
                }
                Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                    return Err(CatError::SourceNotFound(request.path.clone()));
                }
                Ok(resp) => {
                    last_error = Some(CatError::Remote(format!(
                        "source api returned {} for {}",
                        resp.status(),
                        request.path
                    )));
                }
                Err(e) => {
                    last_error = Some(CatError::Remote(e.to_string()));
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        Err(last_error.unwrap_or_else(|| CatError::Remote("unknown error".into())))
    }
}

#[derive(Debug, serde::Deserialize)]
struct RemoteFileResponse {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    revision: String,
    path: String,
    content: String,
    content_hash: String,
    #[serde(default)]
    size: u64,
}

#[async_trait::async_trait]
impl SourceResolver for RemoteSourceResolver {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile> {
        self.fetch_one(&request).await
    }

    async fn resolve_batch(
        &self,
        requests: Vec<SourceRequest>,
    ) -> CatResult<Vec<SourceFile>> {
        let mut files = Vec::with_capacity(requests.len());
        // 简单分批逐个请求；批量接口由 Spring Boot 侧提供时切换为单次 POST。
        for request in &requests {
            match self.fetch_one(request).await {
                Ok(file) => files.push(file),
                Err(CatError::SourceNotFound(path)) => {
                    tracing::warn!(path, "remote file missing");
                }
                Err(e) => return Err(e),
            }
        }
        Ok(files)
    }
}
