//! LocalSourceResolver：直接读取本地工作区文件并计算 SHA-256。

use crate::resolver::{SourceFile, SourceRequest, SourceResolver};
use cat_core::{content_hash, CatError, CatResult};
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
    /// 错误分类：NotFound 报 SourceNotFound（允许回退）；权限/IO 等硬错误上抛。
    fn safe_path(&self, relative: &str) -> CatResult<PathBuf> {
        let joined = self.root.join(relative);
        let canonical = joined.canonicalize().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CatError::SourceNotFound(relative.to_string())
            } else {
                CatError::Io(e)
            }
        })?;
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
        // 默认只接受 UTF-8：Hash 与解析内容必须对应同一份数据。
        let content = String::from_utf8(bytes.clone())
            .map_err(|_| CatError::Config(format!("file is not valid utf-8: {}", request.path)))?;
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

    async fn resolve_batch(&self, requests: Vec<SourceRequest>) -> CatResult<Vec<SourceFile>> {
        let mut files = Vec::with_capacity(requests.len());
        for request in requests {
            match self.resolve(request).await {
                Ok(file) => files.push(file),
                // 文件缺失允许跳过；权限/编码/IO 等硬错误不得静默吞掉
                Err(CatError::SourceNotFound(path)) => {
                    tracing::warn!(path, "local file missing");
                }
                Err(other) => return Err(other),
            }
        }
        Ok(files)
    }
}

/// 大型项目默认忽略的目录（构建产物、IDE、依赖目录）。
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "build",
    "out",
    ".idea",
    ".gradle",
    "node_modules",
];

/// 递归枚举工作区下指定扩展名的文件（返回相对路径，使用 '/' 分隔）。
/// 跳过 IGNORED_DIRS、`.gitignore` 命令的条目与符号链接目录，避免遍历循环或扫描到工作区之外。
pub async fn collect_files(root: &Path, extension: &str) -> CatResult<Vec<String>> {
    let gitignore = load_gitignore(root);
    let mut result = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries = tokio::fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            let file_type = entry.file_type().await?;
            if file_type.is_symlink() {
                // 符号链接一律跳过，防止遍历循环或逃出工作区
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if gitignore
                .iter()
                .any(|rule| rule_matches(rule, &rel, path.is_dir()))
            {
                continue;
            }
            if path.is_dir() {
                if IGNORED_DIRS.contains(
                    &path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .as_deref()
                        .unwrap_or(""),
                ) {
                    continue;
                }
                stack.push(path);
            } else if path
                .extension()
                .map(|ext| ext == extension)
                .unwrap_or(false)
            {
                result.push(rel);
            }
        }
    }
    Ok(result)
}

/// O55：读取工作区根目录的 `.gitignore`（简单规则集）。
/// 支持注释（#）、空行、目录名（匹配路径段）与 `*` 通配的文件名模式。
fn load_gitignore(root: &Path) -> Vec<String> {
    match std::fs::read_to_string(root.join(".gitignore")) {
        Ok(content) => content
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// 简化的 gitignore 规则匹配：条目匹配相对路径的任一路径段，
/// 或（含 `*`/`.` 时）对文件名做通配匹配。目录条目（无扩展名的段）不匹配文件。
fn rule_matches(rule: &str, rel_path: &str, is_dir: bool) -> bool {
    let rule = rule.trim_end_matches('/');
    let segments: Vec<&str> = rel_path.split('/').collect();
    // 通配模式（含 * 或 .）：对完整相对路径与文件名做模式匹配
    if rule.contains('*') || rule.contains('.') {
        let name = segments.last().copied().unwrap_or("");
        return glob_match(rule, name) || glob_match(rule, rel_path);
    }
    // 纯目录名：匹配任一路径段（目录或位于该目录下的文件）
    let _ = is_dir;
    segments.contains(&rule)
}

/// 极简 glob：只支持 `*` 通配（跨段不支持）。
fn glob_match(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((prefix, suffix)) => {
            text.starts_with(prefix)
                && text.ends_with(suffix)
                && text.len() >= prefix.len() + suffix.len()
        }
    }
}
