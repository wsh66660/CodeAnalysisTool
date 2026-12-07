//! Tree-sitter Java AST 封装。

pub mod parser;

pub use parser::{field_text, parse_java, to_location, JavaParser};
