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

    /// 污点分析：从 Source 模式追踪到 Sink 模式的传播路径。
    Analyze {
        #[command(subcommand)]
        analyze: AnalyzeCommands,
    },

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
        /// full = 全量；incremental = 基于基线版本的文件级增量。
        #[arg(long, default_value = "full")]
        mode: String,
        /// 增量模式的基线版本 revision。
        #[arg(long)]
        base_revision: Option<String>,
        /// Git diff 输出文件（`git diff --name-status base..head` 的结果），
        /// 行格式为 `M<TAB>path` / `A<TAB>path` / `D<TAB>path`。
        #[arg(long)]
        git_diff: Option<String>,
        /// 远程 Source API 地址（提供后启用 Hybrid 模式：本地优先，缺失时远程获取）。
        #[arg(long)]
        remote: Option<String>,
    },

    /// 查询已保存的分析结果。
    Query {
        #[command(subcommand)]
        query: QueryCommands,
    },

    /// 项目管理。
    Project {
        #[command(subcommand)]
        project: ProjectCommands,
    },
}

#[derive(Subcommand)]
pub enum ProjectCommands {
    /// 列出全部项目。
    List {
        #[arg(long, default_value = "./data/code-analysis.db")]
        db: String,
    },
    /// 查看项目状态（版本列表 + 最新版本统计）。
    Status {
        #[arg(long)]
        project_id: String,
        #[arg(long, default_value = "./data/code-analysis.db")]
        db: String,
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
    /// 现场构建指定方法的 CFG 并输出 DOT。
    Cfg {
        /// 方法名或全限定名片段。
        #[arg(long)]
        method: String,
        /// 本地源码目录（用于定位方法所在文件）。
        #[arg(long)]
        source: String,
    },
    /// 现场构建指定方法的方法内数据流（定义-使用）。
    Dataflow {
        #[arg(long)]
        method: String,
        #[arg(long)]
        source: String,
    },
    /// 程序切片：指定方法内变量的前向/后向切片。
    Slice {
        #[arg(long)]
        method: String,
        #[arg(long)]
        variable: String,
        #[arg(long, default_value = "backward")]
        direction: String,
        #[arg(long)]
        source: String,
    },
}

#[derive(Subcommand)]
pub enum AnalyzeCommands {
    /// 污点分析。
    Taint {
        #[arg(long)]
        project_id: String,
        #[arg(long)]
        source: String,
        /// Source 模式，如 HttpServletRequest.getParameter（可多次）。
        #[arg(long = "source-pattern")]
        source_patterns: Vec<String>,
        /// Sink 模式，如 Statement.executeUpdate（可多次）。
        #[arg(long = "sink-pattern")]
        sink_patterns: Vec<String>,
        /// 输出格式：json 或 sarif。
        #[arg(long, default_value = "json")]
        format: String,
    },
}
