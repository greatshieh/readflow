# ReadFlow

> **从信息流，到判断** —— 本地优先的行业 / 市场研究工作台，无账户、无云端，数据与密钥全部留在你自己的机器上。

基于 **Tauri 2 + Vue 3 + Rust** 的桌面研究工作台。RSS 只是信息入口之一：订阅、正文、高亮、AI 摘要与翻译、研究事件抽取，
全部在本机完成：网络请求、RSS 解析、AI 调用与 SQLite 读写都在 Rust 侧，前端只负责渲染与交互。

---

## 功能

**首页（启动落点）**
- 三段式分流：今天进来了什么（读数 + 开始阅读）→ 今天要推进什么（待办 + 趋势）→ 今天产出什么（日报 / 速览图）
- 跨天首次启动进首页，同一天回来恢复上次视图（可在设置里改成每次首页或每次恢复）

**订阅与分组**
- 添加 / 编辑 / 删除订阅源，自动抓取站点图标并在图标失效时回退为首字母头像
- OPML 导入与导出
- 自动分组：按 RSSHub 路由前缀 → 配置的实例 → 主机名归组，绝不粗暴按域名切分
- 新增订阅时按候选实例列表顺序探测 RSSHub 连通性，失败静默回退首选实例，不打断操作

**阅读**
- 三栏布局（订阅 / 文章列表 / 正文），无边框自定义标题栏
- 按日期分组、已读与未读、收藏、全文搜索、分页加载
- 正文高亮：选中即变色标记，支持多色与逐条删除

**资料库（笔记与研报）**
- 导入 PDF 与 Markdown：Markdown 复制到笔记根目录的 `导入/` 并按笔记索引（文件即真源），
  PDF 存进应用自己的文档目录，库内只存索引与批注
- PDF 阅读器：适应页面 / 适应宽度 / 定值缩放（`Ctrl` + 滚轮以光标为中心）、页码跳转，
  `←` `→` / `PageUp` `PageDown` 翻页，`Home` `End` 到首尾页
- 高亮批注：PDF 框选保存、侧栏统一收口并可写笔记；Markdown 笔记用**引文锚点**定位，
  编辑改动前后的字仍能标回去，定位不到时显式标「未定位」而不是画错位置
- 导入时抽正文建全文索引；中断的导入会在下次启动自动补建（纯扫描件不反复重试）

**AI 增强**
- 单篇摘要、全文翻译，模型与 Base URL 完全自定义（DeepSeek / GLM / Qwen / Ollama 等任何
  OpenAI 兼容接口）
- 每日阅读简报、智能摘要分组

**研究流水线**
- 实体管理（启停 / 改名与别名合并 / 归属到公司 / 彻底删除并拉黑）→ 单篇或批量事件抽取 → 时间线 → 报告
- 实体名自动收敛：抽取时把已收录清单注入提示词，遇到不认识的名字再批量判一次「是不是已有实体的
  另一种写法」，命中即并成别名；改名等同于「把某个别名提升为主名」，旧名自动留作别名，历史一条不动
- 归属（产品 / 子公司 / 人物 → 公司）：实体列表按公司展开成树，时间线与仪表盘显示「属于 X」；
  只影响展示与分组，不改评分，也不改事件记在谁头上
- 覆盖清单：给每个标的写「为什么盯」与「退出条件」，没写退出条件会显式告警
- 论点台账：一句能被推翻的判断 + 支持 / 反驳证据（反驳永远置顶）+ 变更留痕 + 周复盘
- 长期无动静提醒：覆盖清单里连续 14 天零事件的标的会进入待办——"该发生的没发生"本身是信号
- 要闻速览图：归纳**昨天整日**的全部信息源，导出 1080 宽长图 PNG（高度随内容，最短 720；预览与导出同一 Canvas 实现）。版式为标题 → 导语 → 要点 → **国内市场** → 主题，其中「国内市场」一块只从中文素材归纳（一句方向判断 + 2–3 条带数字的事实），避免海外大事占满要点配额后国内一条都不剩。同一覆盖日期只归纳一次并落存档，重开看到的是同一张；想换一版需手动「重新归纳」
- 报告分两类：周期报告（日 / 周 / 月，按时间切窗）与按实体聚合的研究报告，可输出到应用内、Obsidian 或两者
- 实体共现关系图：主屏全宽画布；「今天要处理」把到期项挑成一条摘要
- 从报告 / 时间线 / 论点证据点开原文后，顶部留一条来源栏，可一键回到原处
- 自动化任务（cron）驱动批量抽取与定时报告，全流程无人值守
- 详细用法见 [操作指南](docs/user-guide.md)

**行情与预警（下一版启用）**
- 行情面板：新浪免配置实时快照 + Tushare / 东财（填 Key 后启用）；财报日历直接读本地表
- 价格预警：按标的设阈值，交易日定时检查，命中推系统通知
- 本版聚焦信息收集、整理与输出，行情从主界面收起；代码与凭据保留，下一版重新挂出

**自动化与外观**
- 定时刷新与自定义自动化任务
- 明暗主题（配色固定为紫罗兰单色，不提供多色强调色）、界面字体 / 阅读字体 / 字号 / 缩放，全部可调
- 系统托盘（左键显示隐藏，右键菜单）、应用内快捷键（`?` 看一览；无系统级全局热键）

**数据**
- 收录统计、数据库备份 / 恢复 / 清理
- 单向导出到 Obsidian

---

## 技术栈

| 层 | 选型 |
|---|---|
| 桌面框架 | Tauri 2（无边框窗口 + 系统托盘） |
| 前端 | Vue 3 `<script setup>` + TypeScript + Vite + Pinia |
| 后端 | Rust（tokio + sqlx + reqwest + chrono） |
| 数据库 | SQLite（本地单文件，无服务端） |

---

## 快速开始

### 环境要求

- Node.js ≥ 18，Rust ≥ 1.77
- **Linux** 还需安装 Tauri 的系统依赖：

  ```bash
  sudo apt update
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
      libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
  ```

- **macOS**：`xcode-select --install`
- **Windows**：MSVC 工具链 + WebView2 Runtime

### 开发与运行

```bash
npm install
npm run tauri:dev      # 开发模式（自动在 1420 端口起 Vite）
npm run tauri:build    # 打包安装包（.deb / .AppImage / .dmg / .msi 等）
```

### 校验

```bash
npm run typecheck      # .vue + .ts 类型检查（vue-tsc）
npm run build:frontend # 前端打包
cd src-tauri && cargo test --lib && cargo check --lib
```

> `npm run build` = 上面「类型检查 + 打包」两步串联，供人工 / CI 使用；
> Tauri 的 `beforeBuildCommand` 只指向 `build:frontend`，类型检查不阻塞出包。

---

## 项目结构

```
src/                      前端
  components/             UI 组件（BaseModal / AppSwitch 等基础设施见 styles.css 与各自文件头）
  stores/                 Pinia：feeds / articles / tags / settings / research / ui …
  utils/                  appearance（外观应用）、dialogStack（弹窗计数）…
  styles.css              设计令牌单一来源：色彩 / 阴影 / 间距 / 字号
src-tauri/src/
  lib.rs                  IPC 边界：全部 Tauri 命令（当前 185 个）的唯一注册与入口
  db.rs                   数据访问层与 Schema
  notes.rs                笔记库：目录扫描 / 索引 / 导入（Markdown 落成笔记）/ 批注级联
  documents.rs            PDF 库：导入、字节流、抽文本、高亮批注
  rss.rs                  RSS 抓取与正文清洗
  ai.rs                   AI 调用（摘要 / 翻译 / 日报简报 / 文章追问）
  scheduler.rs            定时刷新与自动化任务
  research/               实体 / 事件 / 周期报告 / 论点台账（extract / normalize / aliases / report / period / thesis …）
  market/                 行情与财务数据（Sina 免配置快照，Tushare / 东财按需填 Key）
  grouping.rs             订阅源自动分组
  rsshub.rs               RSSHub 实例探测与分组键推导
  opml.rs                 OPML 导入导出
  obsidian.rs             Obsidian 导出
  fonts.rs                系统字体枚举（零依赖解析 SFNT）
  notify.rs               系统通知（三重门：句柄 / 开关 / 窗口离开）
  net.rs                  共享 HTTP 客户端
  tray.rs                 系统托盘
  icons/                  应用图标（regen-icons.sh 可重出全套）
```

产品定位与关键设计取舍见本地设计记录 `deliverables/design/`（弹窗体系、周期报告、论点台账的定稿理由）。
该目录属于开发过程产物，**不随仓库分发**，clone 后不存在属正常现象。

---

## 数据与隐私

- **无账户体系**，不连接任何自建服务端。
- 数据库位置：
  - Linux：`~/.local/share/cn.readflow.app/readflow.db`
  - macOS：`~/Library/Application Support/cn.readflow.app/readflow.db`
  - Windows：`%APPDATA%\cn.readflow.app\readflow.db`
- 笔记的**真源是磁盘上的 Markdown 文件**（设置里指定的笔记目录），SQLite 只存索引；
  导入的 PDF 存在同目录下的 `documents/`，库内只存元信息、抽取的正文与批注。
- AI API Key 只写入本地 SQLite，设置页出于安全考虑**不回填明文**，仅以「已配置 / 未配置」提示状态。
- 正文一律使用 RSS 自带的 `content` / `summary`，**不做网页全文抓取**；入库 HTML 经 `ammonia` 清洗。

---

## 开发约定

- **前后端边界**：所有网络、RSS 解析、AI 与 SQLite 操作都在 Rust 侧；前端只做渲染、格式化与
  已加载数据的排序过滤，通过 `invoke('cmd', { camelCase })` 调用。
- **Schema 一次成型**：表结构直接写在 `db.rs::create_tables` 中，不使用 `ALTER TABLE` 补丁式迁移。
- **注释**：文件头写职责，函数头写「做什么 + 为什么 + 参数 + 返回 + 错误」；注释中文，标识符英文。
- **样式**：颜色、阴影、间距、字号一律引用 `styles.css` 的设计令牌，组件内禁止字面量色值。

---

## 许可证

本项目采用 MIT 许可证。
