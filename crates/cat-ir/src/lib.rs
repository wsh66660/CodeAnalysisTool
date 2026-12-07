//! 统一中间表示（Unified IR）。
//!
//! 分析算法（CFG/DFG/Call Graph）只依赖本 crate 的模型，
//! 不直接依赖 tree-sitter AST 或具体语言。

pub mod edge;
pub mod location;
pub mod program;
pub mod signature;
pub mod symbol;

pub use edge::{
    CallEdgeMeta, Confidence, DispatchType, EdgeKind, FieldAccessKind, IrEdge, IrNode, IrNodeKind,
};
pub use location::SourceLocation;
pub use program::{
    CallSite, FieldAccess, ImportInfo, MethodInfo, ParameterInfo, Program, TypeInfo, VarPointsTo,
};
pub use symbol::{Symbol, SymbolKind};
