//! 统一图节点与边模型。

use crate::location::SourceLocation;
use cat_core::{EdgeId, MethodKey, NodeId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IrNodeKind {
    Module,
    Package,
    Class,
    Interface,
    Method,
    Constructor,
    Parameter,
    Field,
    Variable,
    Statement,
    Expression,
    CallSite,
    BasicBlock,
    Instruction,
    Return,
    Exception,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrNode {
    pub id: NodeId,
    pub kind: IrNodeKind,
    pub method_key: Option<MethodKey>,
    pub symbol_id: Option<String>,
    pub location: Option<SourceLocation>,
    pub properties: serde_json::Value,
}

/// 图关系类型（对应设计文档 5.4 节）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeKind {
    Contains,
    Declares,
    Extends,
    Implements,
    Calls,
    Reads,
    Writes,
    Defines,
    Uses,
    FlowsTo,
    ParameterToArgument,
    ReturnToCaller,
    FieldRead,
    FieldWrite,
    DependsOn,
    ControlDependsOn,
    Throws,
    Catches,
}

/// 字段访问类型（设计文档 5.4 节 FIELD_READ / FIELD_WRITE）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldAccessKind {
    Read,
    Write,
}

/// 调用边的分派与置信度信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallEdgeMeta {
    pub call_site: SourceLocation,
    pub dispatch_type: DispatchType,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispatchType {
    Static,
    Virtual,
    Interface,
    Constructor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Confidence {
    Exact,
    Candidate,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrEdge {
    pub id: EdgeId,
    pub source: NodeId,
    pub target: NodeId,
    pub kind: EdgeKind,
    pub properties: serde_json::Value,
}
