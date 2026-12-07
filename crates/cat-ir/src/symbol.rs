//! 符号模型：类、方法、字段、变量的统一索引单元。

use crate::location::SourceLocation;
use cat_core::SymbolId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SymbolKind {
    Package,
    Class,
    Interface,
    Enum,
    Annotation,
    Record,
    Method,
    Constructor,
    Field,
    Parameter,
    LocalVariable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Symbol {
    pub id: SymbolId,
    pub kind: SymbolKind,
    /// 全限定名，例如 com.demo.UserService#getUser(java.lang.String)
    pub qualified_name: String,
    pub name: String,
    pub owner: Option<SymbolId>,
    pub signature: Option<String>,
    pub location: SourceLocation,
}
