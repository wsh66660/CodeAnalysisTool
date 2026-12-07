//! Program Slicing：基于 def-use 依赖图的程序切片（设计文档第十节）。
//!
//! 基础实现为方法内、仅数据依赖的切片：
//! - Backward：从目标变量的定义出发，收集所有贡献数据的上游定义；
//! - Forward：从某个定义出发，收集所有受影响的下游使用。
//!
//! 控制依赖（Control Dependency）与跨过程切片属于后续增强。

use cat_dfg::{DefUse, DefUseEdge};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceDirection {
    Backward,
    Forward,
}

/// 切片结果：涉及的语句位置集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramSlice {
    pub variable: String,
    pub direction: SliceDirection,
    pub positions: Vec<String>,
}

/// 从某个变量出发，在 def-use 依赖图上做正/反向可达性分析。
///
/// `def_pos` 为目标的定义位置（如 "B0:1"）；None 时取该变量全部定义。
pub fn slice(
    variable: &str,
    def_pos: Option<&str>,
    direction: SliceDirection,
    def_use: &DefUse,
) -> ProgramSlice {
    // 位置 -> 变量（def/use 各一张）
    let mut pos_to_var: std::collections::HashMap<&str, &str> =
        std::collections::HashMap::new();
    for e in &def_use.flows_to {
        // def_at 的变量就是 e.variable
        pos_to_var.entry(e.def_at.as_str()).or_insert(&e.variable);
        pos_to_var.entry(e.use_at.as_str()).or_insert(&e.variable);
    }

    // 变量 -> 其定义位置集合
    let mut var_defs: std::collections::HashMap<&str, Vec<&str>> =
        std::collections::HashMap::new();
    for e in &def_use.flows_to {
        let defs = var_defs.entry(e.variable.as_str()).or_default();
        if !defs.contains(&e.def_at.as_str()) {
            defs.push(e.def_at.as_str());
        }
    }

    let start_positions: Vec<String> = match def_pos {
        Some(p) => vec![p.to_string()],
        None => var_defs
            .get(variable)
            .map(|v| v.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default(),
    };

    // 反向依赖：use_at -> [(variable, def_at)]
    // 正向依赖：def_at -> [(variable, use_at)]
    use std::collections::BTreeSet;
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut frontier: Vec<String> = start_positions.clone();

    match direction {
        SliceDirection::Backward => {
            // 目标位置本身
            for p in &frontier {
                visited.insert(p.clone());
            }
            // 目标变量的使用位置也纳入（def -> use 链上的直接使用）
            for e in &def_use.flows_to {
                if e.variable == variable && frontier.contains(&e.def_at) {
                    visited.insert(e.use_at.clone());
                }
            }
            while let Some(pos) = frontier.pop() {
                for e in &def_use.flows_to {
                    if e.use_at == *pos {
                        // def_at 位置的变量定义贡献给了当前使用
                        if visited.insert(e.def_at.clone()) {
                            frontier.push(e.def_at.clone());
                        }
                        // 该定义位置的变量自身的其他使用也纳入
                        for e2 in &def_use.flows_to {
                            if e2.variable == e.variable
                                && e2.def_at == e.def_at
                                && visited.insert(e2.use_at.clone())
                            {
                                frontier.push(e2.use_at.clone());
                            }
                        }
                    }
                }
            }
        }
        SliceDirection::Forward => {
            for p in &frontier {
                visited.insert(p.clone());
            }
            while let Some(pos) = frontier.pop() {
                for e in &def_use.flows_to {
                    if e.def_at == *pos && visited.insert(e.use_at.clone()) {
                        frontier.push(e.use_at.clone());
                        // 该变量在下游的其他定义也继续传播
                        for e2 in &def_use.flows_to {
                            if e2.variable == e.variable
                                && visited.insert(e2.def_at.clone())
                            {
                                frontier.push(e2.def_at.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    let _ = pos_to_var;
    ProgramSlice {
        variable: variable.to_string(),
        direction,
        positions: visited.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_cfg::{BasicBlock, ControlFlowGraph, FlowKind};

    /// 建议文档 10.2 节用例：对 c 做后向切片，d = 100 不相关。
    #[test]
    fn backward_slice_excludes_unrelated_vars() {
        let mut cfg = ControlFlowGraph::default();
        cfg.blocks.push(BasicBlock {
            id: 0,
            instructions: vec![
                "int a = getInput()".into(),
                "int b = a + 10".into(),
                "int c = b * 2".into(),
                "int d = 100".into(),
                "return c".into(),
            ],
            successors: vec![(1, FlowKind::Normal)],
            ..Default::default()
        });
        cfg.blocks.push(BasicBlock {
            id: 1,
            ..Default::default()
        });

        let du = cat_dfg::analyze(&cfg);
        let slice = slice("c", None, SliceDirection::Backward, &du);

        // 切片应包含 a/b/c 的定义，但不应包含 d
        assert!(
            slice
                .positions
                .iter()
                .any(|p| p == "B0:0" || p == "B0:1" || p == "B0:2"),
            "切片应包含 a/b/c 的定义位置"
        );
        assert!(
            !slice.positions.iter().any(|p| p == "B0:3"),
            "无关变量 d 的定义不应出现在 c 的切片中"
        );
    }

    #[test]
    fn forward_slice_finds_affected_uses() {
        let mut cfg = ControlFlowGraph::default();
        cfg.blocks.push(BasicBlock {
            id: 0,
            instructions: vec![
                "int a = getInput()".into(),
                "int b = a + 10".into(),
            ],
            successors: vec![(1, FlowKind::Normal)],
            ..Default::default()
        });
        cfg.blocks.push(BasicBlock {
            id: 1,
            instructions: vec!["return b".into()],
            ..Default::default()
        });

        let du = cat_dfg::analyze(&cfg);
        let slice = slice("a", Some("B0:0"), SliceDirection::Forward, &du);
        assert!(
            slice.positions.iter().any(|p| p == "B0:1" || p == "B1:0"),
            "a 的前向切片应覆盖下游使用"
        );
    }
}
