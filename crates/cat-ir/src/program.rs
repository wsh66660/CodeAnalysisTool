//! 统一 IR 的程序级结构：类型、方法与 Program 容器。

use crate::location::SourceLocation;
use crate::symbol::Symbol;
use cat_core::{MethodKey, ProjectId, Revision, SymbolId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeInfo {
    pub symbol: Symbol,
    pub super_class: Option<String>,
    pub interfaces: Vec<String>,
    pub methods: Vec<MethodKey>,
    pub fields: Vec<SymbolId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterInfo {
    pub name: String,
    pub type_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MethodInfo {
    pub key: MethodKey,
    pub owner_type: Option<String>,
    pub name: String,
    pub parameters: Vec<ParameterInfo>,
    pub return_type: Option<String>,
    pub location: SourceLocation,
    /// 方法体的字节范围；body 为 None 表示接口方法或抽象方法。
    pub body_range: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Program {
    pub project_id: ProjectId,
    pub revision: Revision,
    pub types: Vec<TypeInfo>,
    pub methods: Vec<MethodInfo>,
    pub symbols: Vec<Symbol>,
}

impl Program {
    pub fn new(project_id: ProjectId, revision: Revision) -> Self {
        Self {
            project_id,
            revision,
            types: Vec::new(),
            methods: Vec::new(),
            symbols: Vec::new(),
        }
    }
}
