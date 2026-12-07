# CodeAnalysisTool

Rust 开发的独立静态代码分析工具，面向 AI 代码诊断的程序结构分析、数据流分析和安全分析引擎。

## 定位

- **独立二进制 CLI**，不依赖 JDK 运行环境。
- 第一阶段支持 **Java**，通过语言前端扩展其他语言。
- **Local First + Remote Fallback**：优先读取本地源码，缺失时向 Spring Boot 服务端按需获取。
- 首次全量建立项目基础索引，后续按需深度分析与增量更新。
- 数据库默认 **SQLite**，可配置切换 MySQL。
- 后续分析能力覆盖：AST、CFG、DFG、Call Graph、CPG、Taint Analysis、Program Slicing，结果支持 JSON / SARIF。

## 架构

```
源码按需获取 → AST 解析 → 符号和类型解析 → 统一 IR
  → Call Graph / CFG / DFG → CPG → Taint Analysis / Program Slicing → 诊断结果
```

| Crate | 职责 |
| --- | --- |
| `cat-cli` | CLI 命令行入口（`code-analysis-tool`） |
| `cat-core` | 全局 ID、错误类型、项目与版本模型、分析完整性记录 |
| `cat-ir` | 统一中间表示：符号、图节点/边、SourceLocation |
| `cat-source` | Source Resolver（local / remote / hybrid）+ 内容寻址源码缓存 |
| `cat-parser` | Tree-sitter Java AST 封装与位置映射 |
| `cat-java` | Java 语言前端：符号索引提取 |
| `cat-storage` | SQLite Repository（projects / analysis_versions / source_files / symbols） |

## 构建

需要 Rust 1.75+。macOS 上若 `/usr/bin/gcc` 绑定了过旧的 Xcode SDK，请用 clang 构建：

```bash
CC=clang CFLAGS="-isysroot $(xcrun --show-sdk-path)" cargo build --release
```

## 使用

```bash
# 打印版本
code-analysis-tool version

# 注册项目
code-analysis-tool init --project-id project-001 --name demo --language java

# 扫描本地源码，建立符号索引
code-analysis-tool scan \
  --project-id project-001 \
  --source ./workspace \
  --revision abc123 \
  --db ./data/code-analysis.db

# 查询符号
code-analysis-tool query symbols \
  --project-id project-001 \
  --revision abc123 \
  --pattern com.demo \
  --db ./data/code-analysis.db
```

## 规划阶段

1. ✅ 基础框架：Cargo Workspace、CLI、Source Resolver、Java Parser、SQLite 存储
2. AST 与 Symbol Index 完整化（import / 继承 / 方法重载解析）
3. Call Graph（CHA/RTA）与 CFG
4. DFG 与 CPG
5. Taint Analysis 与 Program Slicing
6. 增量分析与性能优化

## 技术栈

`clap` · `tokio` · `reqwest` · `tree-sitter-java` · `sqlx (sqlite/mysql)` · `serde` · `sha2` · `tracing`

## 许可证

Apache-2.0
