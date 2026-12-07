//! CLI 命令定义。

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "code-analysis-tool", version, about = "Rust 静态代码分析工具")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 打印版本号。
    Version,

    /// 初始化项目（注册项目并创建首个分析版本）。
    Init {
        #[arg(long)]
        project_id: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "java")]
        language: String,
    },

    /// 扫描源码目录，建立符号索引。
    Scan {
        #[arg(long)]
        project_id: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        revision: String,
        /// 数据库文件路径。
        #[arg(long, default_value = "./data/code-analysis.db")]
        db: String,
    },

    /// 查询已保存的分析结果。
    Query {
        #[command(subcommand)]
        query: QueryCommands,
    },
}

#[derive(Subcommand)]
pub enum QueryCommands {
    /// 按名称模糊查询符号。
    Symbols {
        #[arg(long)]
        project_id: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        pattern: String,
        #[arg(long, default_value = "./data/code-analysis.db")]
        db: String,
    },
    /// 查询方法的调用边（CALLS）。
    CallGraph {
        #[arg(long)]
        project_id: String,
        #[arg(long)]
        revision: String,
        /// 方法全限定名或其中片段。
        #[arg(long)]
        function: String,
        #[arg(long, default_value = "./data/code-analysis.db")]
        db: String,
    },
}
