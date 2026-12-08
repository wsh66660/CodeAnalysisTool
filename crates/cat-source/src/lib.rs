//! 源码获取模块：Local First + Remote Fallback + Content Cache。

pub mod cache;
pub mod hybrid;
pub mod local;
pub mod remote;
pub mod resolver;

pub use cache::ContentCache;
pub use hybrid::HybridSourceResolver;
pub use local::{collect_files, LocalSourceResolver};
pub use remote::{BatchResolveResult, ManifestEntry, RemoteSourceResolver, SourceFetchError};
pub use resolver::{FetchBudget, SourceFile, SourceRequest, SourceResolver};
