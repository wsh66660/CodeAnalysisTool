//! 基础 SSA：变量的版本化重命名（设计文档 8.4 节）。
//!
//! 按定义位置顺序为每个变量的定义编号（a0、a1、…），
//! 使用位置归属到其前最近一次定义的版本。
//!
//! 限制：不含 φ 函数（分支汇合的精确 φ 插入属于后续增强），
//! 循环回边上的使用按块序近似归属。伪函数以文档注释说明。

use crate::DefUse;

/// 一个 SSA 定义：变量的第 `version` 次定义，位于 `def_at`。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SsaDef {
    pub base: String,
    pub version: u32,
    pub def_at: String,
}

/// 一个 SSA 使用：引用某变量的第 `version` 次定义。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SsaUse {
    pub base: String,
    pub version: u32,
    pub use_at: String,
}

/// 解析 "B{i}:{j}" 位置为可排序的 (i, j)。
fn parse_pos(pos: &str) -> (usize, usize) {
    let body = pos.trim_start_matches('B');
    let (i, j) = body.split_once(':').unwrap_or((body, "0"));
    (
        i.parse::<usize>().unwrap_or(0),
        j.parse::<usize>().unwrap_or(0),
    )
}

/// 对 def-use 结果做 SSA 版本化重命名。
///
/// 版本归属规则（位置序近似）：变量的定义按位置排序后编号 a0、a1、…，
/// 使用位置归属到位置序上不晚于它的最近一次定义版本。
/// 不含 φ 函数；分支汇合的精确归属属于后续增强。
pub fn rename(def_use: &DefUse) -> (Vec<SsaDef>, Vec<SsaUse>) {
    let mut defs_out: Vec<SsaDef> = Vec::new();
    let mut uses_out: Vec<SsaUse> = Vec::new();

    for (var, defs) in &def_use.defs {
        let mut positions: Vec<(usize, usize)> =
            defs.iter().map(|p| parse_pos(p)).collect();
        positions.sort();

        for (version, def_at) in defs.iter().enumerate() {
            defs_out.push(SsaDef {
                base: var.clone(),
                version: version as u32,
                def_at: def_at.clone(),
            });
        }

        if let Some(use_list) = def_use.uses.get(var) {
            for use_at in use_list {
                let upos = parse_pos(use_at);
                // 位置序 ≤ 使用位置的定义个数 - 1 即归属版本
                let count = positions.iter().filter(|p| **p <= upos).count();
                if count == 0 {
                    continue;
                }
                uses_out.push(SsaUse {
                    base: var.clone(),
                    version: (count - 1) as u32,
                    use_at: use_at.clone(),
                });
            }
        }
    }

    defs_out.sort_by(|a, b| {
        parse_pos(&a.def_at).cmp(&parse_pos(&b.def_at)).then(a.version.cmp(&b.version))
    });
    uses_out.sort_by(|a, b| {
        (&a.base, &a.use_at, a.version).cmp(&(&b.base, &b.use_at, b.version))
    });
    uses_out.dedup_by(|a, b| a.base == b.base && a.use_at == b.use_at && a.version == b.version);
    (defs_out, uses_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_cfg::{BasicBlock, ControlFlowGraph, FlowKind};

    /// 多次赋值产生递增版本号（8.4 节示例：x1 = 1; x2 = 2; …）。
    #[test]
    fn multiple_defs_get_incrementing_versions() {
        let mut cfg = ControlFlowGraph::default();
        cfg.blocks.push(BasicBlock {
            id: 0,
            instructions: vec!["x = 1".into()],
            successors: vec![(1, FlowKind::Normal)],
            ..Default::default()
        });
        cfg.blocks.push(BasicBlock {
            id: 1,
            instructions: vec!["x = 2".into(), "return x".into()],
            ..Default::default()
        });

        let du = analyze(&cfg);
        let (defs, uses) = rename(&du);

        let x_defs: Vec<&SsaDef> = defs.iter().filter(|d| d.base == "x").collect();
        assert_eq!(x_defs.len(), 2, "x 应有两次版本化定义");
        assert_eq!(x_defs[0].version, 0);
        assert_eq!(x_defs[1].version, 1);
        // 使用应归属到最新版本 x1
        assert!(uses.iter().any(|u| u.base == "x" && u.version == 1));
    }
}

use std::collections::BTreeMap;
use crate::analyze;
