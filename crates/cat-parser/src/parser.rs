//! Tree-sitter Java AST 封装。
//!
//! 只负责语法解析和位置映射；类型解析、符号绑定在 cat-java 中实现。

use cat_core::CatError;
use cat_ir::SourceLocation;
use tree_sitter::{Parser, Tree};

pub struct JavaParser {
    parser: Parser,
}

/// 解析一个 Java 源文件，返回 tree-sitter 语法树。
pub fn parse_java(path: &str, source: &str) -> Result<Tree, CatError> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_java::LANGUAGE.into())
        .map_err(|e| CatError::Parse {
            file: path.to_string(),
            message: e.to_string(),
        })?;
    parser.parse(source, None).ok_or_else(|| CatError::Parse {
        file: path.to_string(),
        message: "tree-sitter returned no tree".into(),
    })
}

/// 将 tree-sitter 节点的字节范围转换成统一 SourceLocation。
pub fn to_location(file_path: &str, _source: &[u8], node: &tree_sitter::Node) -> SourceLocation {
    let start = node.start_position();
    let end = node.end_position();
    SourceLocation {
        file_path: file_path.to_string(),
        start_line: start.row as u32 + 1,
        start_column: start.column as u32,
        end_line: end.row as u32 + 1,
        end_column: end.column as u32,
        start_byte: node.start_byte() as u32,
        end_byte: node.end_byte() as u32,
    }
}

/// 取节点内指定字段的文本。
pub fn field_text<'a>(source: &'a str, node: tree_sitter::Node<'a>) -> Option<&'a str> {
    node.utf8_text(source.as_bytes()).ok()
}

impl JavaParser {
    pub fn new() -> Result<Self, CatError> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_java::LANGUAGE.into())
            .map_err(|e| CatError::Parse {
                file: "<java>".into(),
                message: e.to_string(),
            })?;
        Ok(Self { parser })
    }

    pub fn parse(&mut self, path: &str, source: &str) -> Result<Tree, CatError> {
        self.parser
            .parse(source, None)
            .ok_or_else(|| CatError::Parse {
                file: path.to_string(),
                message: "tree-sitter returned no tree".into(),
            })
    }
}

impl Default for JavaParser {
    fn default() -> Self {
        Self::new().expect("failed to create JavaParser")
    }
}
