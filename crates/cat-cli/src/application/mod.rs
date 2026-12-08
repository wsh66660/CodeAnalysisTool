//! Application Service 层：CLI 命令的业务逻辑实现。
//!
//! `main.rs` 只负责参数解析与分发；每个服务模块对应一类命令：
//! - `scan_service`：init / scan（含增量分析与原子发布）
//! - `query_service`：symbols / call-graph / cfg / dataflow / slice / project 查询
//! - `taint_service`：analyze taint

pub mod query_service;
pub mod scan_service;
pub mod taint_service;
