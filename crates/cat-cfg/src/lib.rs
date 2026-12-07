//! 方法级 CFG：基本块构建（设计文档第七节）。
//!
//! 支持常见控制结构：顺序、if/else、while/for、return、throw、break。
//! try/catch/finally 的异常控制流在 exception 模块中后续增强，
//! 目前按顺序流处理，不猜测异常边。

use cat_core::CatResult;
use cat_parser::{field_text, to_location, parse_java};
use std::fmt;

/// CFG 边类型（设计文档 7.5 节）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowKind {
    Normal,
    TrueBranch,
    FalseBranch,
    Exception,
    Return,
}

impl fmt::Display for FlowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FlowKind::Normal => write!(f, "NORMAL_FLOW"),
            FlowKind::TrueBranch => write!(f, "TRUE_BRANCH"),
            FlowKind::FalseBranch => write!(f, "FALSE_BRANCH"),
            FlowKind::Exception => write!(f, "EXCEPTION_FLOW"),
            FlowKind::Return => write!(f, "RETURN_FLOW"),
        }
    }
}

/// 基本块（设计文档 7.2 节）。
#[derive(Debug, Clone, Default)]
pub struct BasicBlock {
    pub id: usize,
    /// 块内语句的源码文本。
    pub instructions: Vec<String>,
    pub successors: Vec<(usize, FlowKind)>,
    pub predecessors: Vec<usize>,
}

/// 一个方法的 CFG。
#[derive(Debug, Clone, Default)]
pub struct ControlFlowGraph {
    pub method: String,
    pub blocks: Vec<BasicBlock>,
    pub entry: usize,
    pub exit: usize,
}

impl ControlFlowGraph {
    /// DOT 格式输出，便于调试与展示。
    pub fn to_dot(&self) -> String {
        let mut out = format!("digraph \"{}\" {{\n  entry;\n  exit;\n", self.method);
        for b in &self.blocks {
            let label = b.instructions.join("\\n");
            out.push_str(&format!("  block_{} [label=\"B{}\\n{}\"][n];\n", b.id, b.id, label));
        }
        for b in &self.blocks {
            for (succ, kind) in &b.successors {
                out.push_str(&format!(
                    "  block_{} -> block_{} [label=\"{kind}\"];\n",
                    b.id, succ
                ));
            }
        }
        out.push_str("}\n");
        out
    }
}

/// 从 Java 源码构建指定方法的 CFG。
///
/// `method_name` 用于定位方法；一个文件中同名方法取第一个匹配。
pub fn build_cfg(file_path: &str, source: &str, method_name: &str) -> CatResult<ControlFlowGraph> {
    let tree = parse_java(file_path, source)?;
    let root = tree.root_node();

    let mut builder = Builder {
        source,
        file_path,
        blocks: Vec::new(),
        method: method_name.to_string(),
    };

    // 递归找目标方法的 body
    if !find_body(root, source, method_name, &mut builder) {
        return Err(cat_core::CatError::Parse {
            file: file_path.to_string(),
            message: format!("method {method_name} not found"),
        });
    }
    Ok(builder.finish())
}

/// exit 块在构建阶段的占位 ID，finish() 中重定向到真实 exit 块。
const EXIT_SENTINEL: usize = usize::MAX;

struct Builder<'a> {
    source: &'a str,
    file_path: &'a str,
    blocks: Vec<BasicBlock>,
    method: String,
}

impl<'a> Builder<'a> {
    fn new_block(&mut self) -> usize {
        let id = self.blocks.len();
        self.blocks.push(BasicBlock {
            id,
            ..Default::default()
        });
        id
    }

    fn add_stmt(&mut self, block: usize, text: String) {
        self.blocks[block].instructions.push(text);
    }

    fn edge(&mut self, from: usize, to: usize, kind: FlowKind) {
        if !self.blocks[from]
            .successors
            .iter()
            .any(|(s, k)| s == &to && k == &kind)
        {
            self.blocks[from].successors.push((to, kind.clone()));
            // exit 占位符（usize::MAX）在 finish() 中重定向，这里不索引
            if to < self.blocks.len() {
                self.blocks[to].predecessors.push(from);
            }
        }
    }

    /// 把语句序列接在 `entry` 之后，返回新的出口块。
    /// 采用"当前块"指针的方式处理分支汇合。
    fn build_seq(
        &mut self,
        node: tree_sitter::Node<'_>,
        entry: usize,
    ) -> usize {
        let mut current = entry;
        for child in cursor_children(node) {
            current = self.build_stmt(child, current);
        }
        current
    }

    /// 构建单条语句，返回控制流汇合到的块。
    fn build_stmt(&mut self, node: tree_sitter::Node<'_>, entry: usize) -> usize {
        match node.kind() {
            "if_statement" => {
                let cond = stmt_text(node, self.source);
                self.add_stmt(entry, format!("if {}", cond));
                let cons = node.child_by_field_name("consequence");
                let alt = node.child_by_field_name("alternative");
                let then_block = self.new_block();
                self.edge(entry, then_block, FlowKind::TrueBranch);
                let mut then_end = then_block;
                if let Some(cons) = cons {
                    then_end = self.build_stmt(cons, then_block);
                }
                let merge = self.new_block();
                self.edge(then_end, merge, FlowKind::Normal);
                if let Some(alt) = alt {
                    let else_block = self.new_block();
                    self.edge(entry, else_block, FlowKind::FalseBranch);
                    let else_end = self.build_stmt(alt, else_block);
                    self.edge(else_end, merge, FlowKind::Normal);
                } else {
                    self.edge(entry, merge, FlowKind::FalseBranch);
                }
                merge
            }
            "while_statement" | "for_statement" | "enhanced_for_statement"
            | "do_statement" => {
                let cond = stmt_text(node, self.source);
                self.add_stmt(entry, format!("loop {cond}"));
                let body = self.new_block();
                self.edge(entry, body, FlowKind::TrueBranch);
                let body_node = node.child_by_field_name("body");
                let body_end = body_node
                    .map(|b| self.build_stmt(b, body))
                    .unwrap_or(body);
                // 回边与出口
                self.edge(body_end, entry, FlowKind::Normal);
                let exit = self.new_block();
                self.edge(entry, exit, FlowKind::FalseBranch);
                exit
            }
            "return_statement" => {
                self.add_stmt(entry, stmt_text(node, self.source));
                self.edge(entry, EXIT_SENTINEL, FlowKind::Return);
                self.new_block()
            }
            "throw_statement" => {
                self.add_stmt(entry, stmt_text(node, self.source));
                self.edge(entry, EXIT_SENTINEL, FlowKind::Exception);
                self.new_block()
            }
            "try_statement" => {
                // try body 的块范围 [try_entry..end) 向每个 catch 建异常边
                self.add_stmt(entry, "try".to_string());
                let start = self.blocks.len();
                let body = node.child_by_field_name("block");
                let mut current = entry;
                if let Some(b) = body {
                    current = self.build_stmt(b, entry);
                }
                let end = self.blocks.len();
                let merge = self.new_block();
                self.edge(current, merge, FlowKind::Normal);

                let mut cc = node.walk();
                let children: Vec<tree_sitter::Node> = node.children(&mut cc).collect();
                for child in children {
                    if child.kind() != "catch_clause" {
                        continue;
                    }
                    let catch_block = self.new_block();
                    let param = child
                        .child_by_field_name("parameter")
                        .map(|p| stmt_text(p, self.source))
                        .unwrap_or_default();
                    self.add_stmt(catch_block, format!("catch ({param})"));
                    // 异常边：try body 内所有块都可能抛出异常进入 catch
                    for blk in entry..end {
                        self.edge(blk, catch_block, FlowKind::Exception);
                    }
                    let catch_end = child
                        .child_by_field_name("body")
                        .map(|b| self.build_stmt(b, catch_block))
                        .unwrap_or(catch_block);
                    self.edge(catch_end, merge, FlowKind::Normal);
                }

                // finally_clause：按顺序流接在 merge 之后
                let mut fc = node.walk();
                let fchildren: Vec<tree_sitter::Node> = node.children(&mut fc).collect();
                for child in fchildren {
                    if child.kind() == "finally_clause" {
                        let mut inner = child.walk();
                        for part in child.children(&mut inner) {
                            if part.kind() == "block" {
                                return self.build_stmt(part, merge);
                            }
                        }
                    }
                }
                merge
            }
            "block" => {
                self.build_seq(node, entry)
            }
            _ => {
                let text = stmt_text(node, self.source);
                // 跳过空语句与孤立括号
                if !text.trim().is_empty()
                    && text.trim() != "{"
                    && text.trim() != "}"
                {
                    self.add_stmt(entry, text);
                }
                entry
            }
        }
    }

    fn exit_block(&mut self) -> usize {
        // exit 块固定为最后一个预留位置，在 finish() 中生成
        usize::MAX
    }    fn finish(mut self) -> ControlFlowGraph {
        let exit = self.blocks.len();
        self.blocks.push(BasicBlock {
            id: exit,
            ..Default::default()
        });
        // 把 build 阶段的 exit 占位（usize::MAX）重定向到真实 exit
        for b in &mut self.blocks {
            for (succ, _kind) in &mut b.successors {
                if *succ == usize::MAX {
                    *succ = exit;
                }
            }
        }
        ControlFlowGraph {
            method: self.method,
            blocks: self.blocks,
            entry: 0,
            exit,
        }
    }
}

fn find_body(
    node: tree_sitter::Node<'_>,
    source: &str,
    method_name: &str,
    builder: &mut Builder<'_>,
) -> bool {
    if node.kind() == "method_declaration" || node.kind() == "constructor_declaration" {
        let name = node
            .child_by_field_name("name")
            .and_then(|n| field_text(source, n))
            .unwrap_or("");
        if name == method_name {
            if let Some(body) = node.child_by_field_name("body") {
                let entry = builder.new_block();
                builder.build_seq(body, entry);
                return true;
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if find_body(child, source, method_name, builder) {
            return true;
        }
    }
    false
}

fn cursor_children<'a>(node: tree_sitter::Node<'a>) -> Vec<tree_sitter::Node<'a>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn stmt_text(node: tree_sitter::Node<'_>, source: &str) -> String {
    node.utf8_text(source.as_bytes())
        .unwrap_or("")
        .trim()
        .to_string()
}

#[allow(dead_code)]
fn location_of(file_path: &str, source: &str, node: tree_sitter::Node<'_>) {
    let _ = to_location(file_path, source.as_bytes(), &node);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_else_has_true_false_branches() {
        let src = r#"
            class A {
                String f(User u) {
                    if (u == null) {
                        return null;
                    }
                    return u.name;
                }
            }
        "#;
        let cfg = build_cfg("A.java", src, "f").unwrap();
        // entry(0) 有 TRUE 和 FALSE 两条分支
        let kinds: Vec<&FlowKind> = cfg.blocks[0].successors.iter().map(|(_, k)| k).collect();
        assert!(kinds.contains(&&FlowKind::TrueBranch));
        assert!(kinds.contains(&&FlowKind::FalseBranch));
        // return 语句连向 exit
        let exit = cfg.exit;
        assert!(cfg.blocks.iter().any(|b| b
            .successors
            .iter()
            .any(|(s, k)| s == &exit && *k == FlowKind::Return)));
    }

    #[test]
    fn try_catch_produces_exception_edges() {
        let src = r#"
            class A {
                int f() {
                    try {
                        return compute();
                    } catch (RuntimeException e) {
                        return -1;
                    }
                }
            }
        "#;
        let cfg = build_cfg("A.java", src, "f").unwrap();
        let exception_edges: Vec<&(usize, FlowKind)> = cfg
            .blocks
            .iter()
            .flat_map(|b| b.successors.iter())
            .filter(|(_, k)| *k == FlowKind::Exception)
            .collect();
        assert!(
            !exception_edges.is_empty(),
            "try body 到 catch 应存在 EXCEPTION 边"
        );
        // catch 块正常结束后应汇合到后续流
        assert!(cfg.blocks.iter().any(|b| b
            .successors
            .iter()
            .any(|(_, k)| *k == FlowKind::Normal)));
    }
}
