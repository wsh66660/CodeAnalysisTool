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

/// Import 索引：Java 类型解析依赖 import 建立短名到全限定名映射。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportInfo {
    pub name: String,
    pub is_static: bool,
    pub is_wildcard: bool,
    pub location: SourceLocation,
}

/// 调用点：Call Graph 的原始输入。
///
/// `resolved_targets` 允许为空（unresolved）或有多个候选（动态分派）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallSite {
    pub caller: MethodKey,
    pub method_name: String,
    pub receiver: Option<String>,
    pub arguments: Vec<String>,
    pub location: SourceLocation,
    pub dispatch_type: crate::edge::DispatchType,
    pub resolved_targets: Vec<MethodKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Program {
    pub project_id: ProjectId,
    pub revision: Revision,
    pub types: Vec<TypeInfo>,
    pub methods: Vec<MethodInfo>,
    pub symbols: Vec<Symbol>,
    pub imports: Vec<ImportInfo>,
    pub call_sites: Vec<CallSite>,
}

impl Program {
    pub fn new(project_id: ProjectId, revision: Revision) -> Self {
        Self {
            project_id,
            revision,
            types: Vec::new(),
            methods: Vec::new(),
            symbols: Vec::new(),
            imports: Vec::new(),
            call_sites: Vec::new(),
        }
    }
}
