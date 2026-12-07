//! Tree-sitter Java AST 封装。

pub mod parser;

pub use parser::{JavaParser, field_text, parse_java, to_location};
