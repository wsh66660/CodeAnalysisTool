//! 方法内 DFG：定义-使用分析（设计文档第八节）。
//!
//! 基于 cat-cfg 的基本块做块级 reaching definitions 近似：
//! - DEF：赋值语句左侧变量、声明并初始化的变量；
//! - USE：表达式/条件中出现的标识符；
//! - FLOWS_TO：某个定义所在块沿 CFG 正向可达的块中，
//!   若同变量被使用，则建立 def → use 数据流边。
//!
//! 别名、对象字段与集合传播属于后续增强，不在本模块猜测。

pub mod cross_method;
pub mod ssa;

use cat_cfg::ControlFlowGraph;
use std::collections::{BTreeMap, BTreeSet};

pub use cross_method::{cross_method_edges, CrossEdgeKind, CrossMethodEdge};
pub use ssa::{rename, SsaDef, SsaUse};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DefUseEdge {
    pub variable: String,
    /// def 位置："B3:1" = 块 3 的第 1 条指令
    pub def_at: String,
    pub use_at: String,
}

#[derive(Debug, Default)]
pub struct DefUse {
    /// 变量 -> 定义位置列表
    pub defs: BTreeMap<String, Vec<String>>,
    /// 变量 -> 使用位置列表
    pub uses: BTreeMap<String, Vec<String>>,
    pub flows_to: Vec<DefUseEdge>,
}

/// 提取一条语句中被赋值（定义）的变量名。
fn def_of(stmt: &str) -> Option<String> {
    // 声明并赋值：`int a = ...` / `Foo f = ...`
    // 赋值：`a = ...`（排除 ==、!=、>=、<=、->）
    let trimmed = stmt.trim();
    for (idx, ch) in trimmed.char_indices() {
        if ch == '=' {
            let next = trimmed[idx + 1..].chars().next();
            if matches!(next, Some('=') | Some('>')) {
                return None;
            }
            let lhs = trimmed[..idx].trim();
            // 赋值左侧最后一个标识符
            let name = lhs
                .split_whitespace()
                .last()
                .unwrap_or("")
                .trim_start_matches("this.")
                .to_string();
            if name
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_')
            {
                return Some(name);
            }
            return None;
        }
    }
    None
}

/// 提取语句中变量使用的近似集合：所有非关键字、非方法调用的标识符。
fn uses_of(stmt: &str) -> BTreeSet<String> {
    const KEYWORDS: &[&str] = &[
        "if", "else", "while", "for", "return", "new", "null", "true", "false", "this", "int",
        "long", "double", "float", "boolean", "char", "byte", "short", "void", "String", "var",
    ];
    let mut uses = BTreeSet::new();
    let mut i = 0usize;
    while i < stmt.len() {
        let c = stmt[i..].chars().next().unwrap();
        // 只在标识符起始字符处进入
        if !(c.is_alphabetic() || c == '_') {
            i += c.len_utf8();
            continue;
        }
        let end = stmt[i..]
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .map(|off| i + off)
            .unwrap_or(stmt.len());
        let ident = &stmt[i..end];
        // 方法调用 foo( 不是变量使用；关键字整词跳过
        let is_call = stmt[end..].starts_with('(');
        if !KEYWORDS.contains(&ident) && !is_call {
            uses.insert(ident.to_string());
        }
        i = end;
    }
    uses
}

/// 对 CFG 做方法内定义-使用分析。
pub fn analyze(cfg: &ControlFlowGraph) -> DefUse {
    let mut result = DefUse::default();
    let mut def_blocks: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut use_blocks: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for block in &cfg.blocks {
        for (i, instr) in block.instructions.iter().enumerate() {
            let pos = format!("B{}:{}", block.id, i);
            if let Some(var) = def_of(instr) {
                result
                    .defs
                    .entry(var.clone())
                    .or_default()
                    .push(pos.clone());
                def_blocks.entry(var).or_default().push(block.id);
            }
            for var in uses_of(instr) {
                result
                    .uses
                    .entry(var.clone())
                    .or_default()
                    .push(pos.clone());
                use_blocks.entry(var).or_default().push(block.id);
            }
        }
    }

    // 块级正向可达：def 所在块可达的块中使用同变量 → def-use 边
    for (var, blocks) in &def_blocks {
        let uses_in = use_blocks.get(var);
        let Some(use_blocks_var) = uses_in else {
            continue;
        };
        let mut reachable: BTreeSet<usize> = BTreeSet::new();
        for b in blocks {
            for block in &cfg.blocks {
                if is_reachable(cfg, *b, block.id) {
                    reachable.insert(block.id);
                }
            }
        }
        for ub in use_blocks_var {
            if reachable.contains(ub) || blocks.contains(ub) {
                for db in blocks {
                    if *db == *ub || is_reachable(cfg, *db, *ub) {
                        // 找一对具体位置输出边（近似：首个 def 对该块内的 use）
                        let def_pos = result
                            .defs
                            .get(var)
                            .and_then(|v| v.first().cloned())
                            .unwrap_or_default();
                        let prefix = format!("B{ub}:");
                        let use_pos = result
                            .uses
                            .get(var)
                            .and_then(|v| {
                                // 同一位置的 def 自身不算使用
                                v.iter()
                                    .find(|p| p.starts_with(&prefix) && **p != def_pos)
                                    .cloned()
                            })
                            .unwrap_or_default();
                        if !use_pos.is_empty() && !def_pos.is_empty() && def_pos != use_pos {
                            result.flows_to.push(DefUseEdge {
                                variable: var.clone(),
                                def_at: def_pos.clone(),
                                use_at: use_pos.clone(),
                            });
                        }
                        break;
                    }
                }
            }
        }
    }
    result.flows_to.sort_by(|a, b| {
        (&a.variable, &a.def_at, &a.use_at).cmp(&(&b.variable, &b.def_at, &b.use_at))
    });
    result
        .flows_to
        .dedup_by(|a, b| a.variable == b.variable && a.def_at == b.def_at && a.use_at == b.use_at);
    result
}

/// block 链上 from 是否可达 to（含自身）。
fn is_reachable(cfg: &ControlFlowGraph, from: usize, to: usize) -> bool {
    if from == to {
        return true;
    }
    let mut stack = vec![from];
    let mut seen = BTreeSet::from([from]);
    while let Some(cur) = stack.pop() {
        for (succ, _) in &cfg.blocks[cur].successors {
            if *succ == to {
                return true;
            }
            if seen.insert(*succ) {
                stack.push(*succ);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_def_use_chain() {
        // 手工构造一个两块 CFG 验证 def-use 链
        let mut cfg = ControlFlowGraph::default();
        cfg.blocks.push(cat_cfg::BasicBlock {
            id: 0,
            instructions: vec!["int a = 10".into()],
            ..Default::default()
        });
        cfg.blocks.push(cat_cfg::BasicBlock {
            id: 1,
            instructions: vec!["int b = a + 20".into()],
            successors: vec![(2, cat_cfg::FlowKind::Normal)],
            ..Default::default()
        });
        cfg.blocks.push(cat_cfg::BasicBlock {
            id: 2,
            instructions: vec!["return c".into()],
            ..Default::default()
        });
        cfg.blocks[0].successors = vec![(1, cat_cfg::FlowKind::Normal)];

        let du = analyze(&cfg);
        assert!(du.defs.contains_key("a"));
        assert!(du.uses.contains_key("a"));
        assert!(
            du.flows_to
                .iter()
                .any(|e| e.variable == "a" && e.use_at.contains("B1:")),
            "a 的定义应流向 B1 中的使用"
        );
    }
}
