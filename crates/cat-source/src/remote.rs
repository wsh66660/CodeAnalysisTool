//! RemoteSourceResolver：请求 Spring Boot Source API 获取源码。
//!
//! 协议对应设计文档 3.5 节：
//! - GET  /api/internal/source/file?projectId=&revision=&path=
//! - POST /api/internal/source/files/batch
//!
//! 所有远程返回内容必须校验 project/revision/path 与 content_hash，
//! 不能只相信服务端数据。

use crate::resolver::{SourceFile, SourceRequest, SourceResolver};
use cat_core::{content_hash, CatError, CatResult};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

/// 批量获取结果：区分"确实不存在"与"请求失败"。
#[derive(Debug, Default)]
pub struct BatchResolveResult {
    pub files: Vec<SourceFile>,
    pub missing: Vec<String>,
    pub failed: Vec<SourceFetchError>,
}

#[derive(Debug)]
pub struct SourceFetchError {
    pub path: String,
    pub message: String,
}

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

    /// 校验返回内容与请求一致，且 content_hash 与本地计算的 SHA-256 一致。
    fn validate(
        &self,
        request: &SourceRequest,
        body: &RemoteFileResponse,
        raw_bytes: usize,
    ) -> CatResult<SourceFile> {
        if body.project_id != request.project_id
            || body.revision != request.revision
            || body.path != request.path
        {
            return Err(CatError::Remote(format!(
                "identity mismatch for {}: got {}/{}/{}, expected {}/{}/{}",
                request.path,
                body.project_id,
                body.revision,
                body.path,
                request.project_id,
                request.revision,
                request.path
            )));
        }
        let local_hash = format!("sha256:{}", content_hash(body.content.as_bytes()));
        if !body.content_hash.is_empty() && body.content_hash != local_hash {
            return Err(CatError::Remote(format!(
                "content hash mismatch for {}: server {}, local {local_hash}",
                request.path, body.content_hash
            )));
        }
        if body.size > 0 && body.size as usize != raw_bytes {
            return Err(CatError::Remote(format!(
                "size mismatch for {}: server {}, actual {raw_bytes}",
                request.path, body.size
            )));
        }
        Ok(SourceFile {
            project_id: body.project_id.clone(),
            revision: body.revision.clone(),
            path: body.path.clone(),
            content: body.content.clone(),
            content_hash: if body.content_hash.is_empty() {
                local_hash
            } else {
                body.content_hash.clone()
            },
            size: raw_bytes as u64,
        })
    }

    async fn fetch_one(&self, request: &SourceRequest) -> CatResult<SourceFile> {
        let url = format!("{}/api/internal/source/file", self.base_url);
        let mut last_error = None;
        for _ in 0..=self.retry_count {
            let req = self.add_auth(self.client.get(&url)).query(&[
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
                    let size = body.content.len();
                    return self.validate(request, &body, size);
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

    /// 真正的批量获取：单次 POST /api/internal/source/files/batch。
    pub async fn fetch_batch(&self, requests: &[SourceRequest]) -> CatResult<BatchResolveResult> {
        if requests.is_empty() {
            return Ok(BatchResolveResult::default());
        }
        let project_id = requests[0].project_id.clone();
        let revision = requests[0].revision.clone();
        let paths: Vec<String> = requests.iter().map(|r| r.path.clone()).collect();

        // 请求集合必须属于同一 project_id 与 revision
        if requests
            .iter()
            .any(|r| r.project_id != project_id || r.revision != revision)
        {
            return Err(CatError::Remote(
                "batch requests must share the same projectId and revision".into(),
            ));
        }

        let url = format!("{}/api/internal/source/files/batch", self.base_url);
        let mut last_error = None;
        for _ in 0..=self.retry_count {
            let req = self
                .add_auth(self.client.post(&url))
                .json(&serde_json::json!({
                    "projectId": project_id,
                    "revision": revision,
                    "paths": paths,
                }));
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body: RemoteBatchResponse = resp
                        .json()
                        .await
                        .map_err(|e| CatError::Remote(e.to_string()))?;
                    let mut result = BatchResolveResult {
                        missing: body.missing,
                        ..BatchResolveResult::default()
                    };
                    // 响应必须完整覆盖请求路径集合：files ∪ missing 之外的
                    // 路径视为服务端异常，记入 failed，不能静默丢失
                    let covered: std::collections::BTreeSet<String> = body
                        .files
                        .iter()
                        .map(|f| f.path.clone())
                        .chain(result.missing.iter().cloned())
                        .collect();
                    for file in body.files {
                        let request = SourceRequest {
                            project_id: project_id.clone(),
                            revision: revision.clone(),
                            path: file.path.clone(),
                        };
                        let size = file.content.len();
                        match self.validate(&request, &file, size) {
                            Ok(validated) => result.files.push(validated),
                            Err(e) => result.failed.push(SourceFetchError {
                                path: file.path,
                                message: e.to_string(),
                            }),
                        }
                    }
                    // 响应必须完整覆盖请求路径集合：files ∪ missing 之外的
                    // 路径视为服务端异常，记入 failed，不能静默丢失
                    let uncovered = paths
                        .iter()
                        .filter(|p| !covered.contains(p.as_str()))
                        .cloned();
                    for path in uncovered {
                        result.failed.push(SourceFetchError {
                            path,
                            message: "path not covered by batch response".into(),
                        });
                    }
                    return Ok(result);
                }
                Ok(resp) => {
                    last_error = Some(CatError::Remote(format!(
                        "batch api returned {}",
                        resp.status()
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RemoteFileResponse {
    project_id: String,
    revision: String,
    path: String,
    content: String,
    #[serde(rename = "contentHash")]
    content_hash: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RemoteBatchResponse {
    files: Vec<RemoteFileResponse>,
    #[serde(default)]
    missing: Vec<String>,
}

#[async_trait::async_trait]
impl SourceResolver for RemoteSourceResolver {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile> {
        self.fetch_one(&request).await
    }

    /// 批量接口优先；服务端不支持批量时回退到逐个请求。
    async fn resolve_batch(&self, requests: Vec<SourceRequest>) -> CatResult<Vec<SourceFile>> {
        match self.fetch_batch(&requests).await {
            Ok(result) => {
                for missing in &result.missing {
                    tracing::warn!(path = %missing, "remote file missing");
                }
                for failed in &result.failed {
                    tracing::warn!(path = %failed.path, error = %failed.message, "remote file failed");
                }
                Ok(result.files)
            }
            Err(CatError::Remote(_)) => {
                // 批量接口不可用时回退为逐个请求
                let mut files = Vec::with_capacity(requests.len());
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
            Err(e) => Err(e),
        }
    }
}
