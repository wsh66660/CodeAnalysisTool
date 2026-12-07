//! 统一图结构：邻接索引 + 遍历。
//!
//! Call Graph、CFG、DFG、CPG 共用的内存图模型；
//! 图遍历只在内存中进行，数据库仅承担持久化。

use cat_core::NodeId;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// 有向多重图：节点 + 带类型的边，邻接表索引支持正向/反向遍历。
#[derive(Debug, Default)]
pub struct Graph {
    nodes: BTreeSet<NodeId>,
    /// 边：(source, target, edge_type)
    edges: Vec<Edge>,
    /// source -> 边下标
    out_index: HashMap<NodeId, Vec<usize>>,
    /// target -> 边下标
    in_index: HashMap<NodeId, Vec<usize>>,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub source: NodeId,
    pub target: NodeId,
    pub edge_type: String,
}

impl Edge {
    pub fn new(source: impl Into<NodeId>, target: impl Into<NodeId>, edge_type: &str) -> Self {
        Self {
            source: source.into(),
            target: target.into(),
            edge_type: edge_type.to_string(),
        }
    }
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, id: impl Into<NodeId>) {
        self.nodes.insert(id.into());
    }

    pub fn add_edge(&mut self, edge: Edge) {
        let idx = self.edges.len();
        self.out_index.entry(edge.source.clone()).or_default().push(idx);
        self.in_index.entry(edge.target.clone()).or_default().push(idx);
        self.edges.push(edge);
    }

    pub fn contains_node(&self, id: &NodeId) -> bool {
        self.nodes.contains(id)
    }

    pub fn nodes(&self) -> impl Iterator<Item = &NodeId> {
        self.nodes.iter()
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// 某节点的全部出边。
    pub fn out_edges(&self, id: &NodeId) -> Vec<&Edge> {
        self.out_index
            .get(id)
            .map(|idxs| idxs.iter().map(|i| &self.edges[*i]).collect())
            .unwrap_or_default()
    }

    /// 某节点的全部入边。
    pub fn in_edges(&self, id: &NodeId) -> Vec<&Edge> {
        self.in_index
            .get(id)
            .map(|idxs| idxs.iter().map(|i| &self.edges[*i]).collect())
            .unwrap_or_default()
    }

    /// 按边类型过滤出边（例如只取 CALLS）。
    pub fn out_edges_of_type<'a>(
        &'a self,
        id: &NodeId,
        edge_type: &str,
    ) -> Vec<&'a Edge> {
        self.out_edges(id)
            .into_iter()
            .filter(|e| e.edge_type == edge_type)
            .collect()
    }

    /// 正向可达闭包（BFS）：从 start 出发沿指定边类型可达的所有节点。
    pub fn reachable_forward(
        &self,
        start: &NodeId,
        edge_type: &str,
    ) -> Vec<NodeId> {
        self.traverse(start, edge_type, Direction::Forward)
    }

    /// 反向可达闭包（BFS）：影响范围分析常用。
    pub fn reachable_backward(
        &self,
        start: &NodeId,
        edge_type: &str,
    ) -> Vec<NodeId> {
        self.traverse(start, edge_type, Direction::Backward)
    }

    fn traverse(
        &self,
        start: &NodeId,
        edge_type: &str,
        direction: Direction,
    ) -> Vec<NodeId> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::from([start.clone()]);
        while let Some(current) = queue.pop_front() {
            let next: Vec<NodeId> = match direction {
                Direction::Forward => self
                    .out_edges_of_type(&current, edge_type)
                    .into_iter()
                    .map(|e| e.target.clone())
                    .collect(),
                Direction::Backward => self
                    .in_edges(&current)
                    .into_iter()
                    .filter(|e| e.edge_type == edge_type)
                    .map(|e| e.source.clone())
                    .collect(),
            };
            for n in next {
                if visited.insert(n.clone()) {
                    queue.push_back(n);
                }
            }
        }
        visited.into_iter().collect()
    }
}

#[derive(Debug, Clone, Copy)]
enum Direction {
    Forward,
    Backward,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build() -> Graph {
        let mut g = Graph::new();
        for n in ["a", "b", "c", "d"] {
            g.add_node(n);
        }
        g.add_edge(Edge::new("a", "b", "CALLS"));
        g.add_edge(Edge::new("b", "c", "CALLS"));
        g.add_edge(Edge::new("d", "b", "CALLS"));
        g
    }

    #[test]
    fn forward_reachable() {
        let g = build();
        let reach = g.reachable_forward(&"a".into(), "CALLS");
        assert!(reach.contains(&"b".into()));
        assert!(reach.contains(&"c".into()));
        assert!(!reach.contains(&"a".into()));
    }

    #[test]
    fn backward_reachable() {
        let g = build();
        let reach = g.reachable_backward(&"b".into(), "CALLS");
        assert!(reach.contains(&"a".into()));
        assert!(reach.contains(&"d".into()));
        assert!(!reach.contains(&"c".into()));
    }
}
