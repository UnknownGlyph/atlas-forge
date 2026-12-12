# Atlas Forge 交接报告

> 写给接手开发的人和 AI。读完这一份，应能构建、运行、测试项目，知道代码在哪里、为什么这样写、哪些地方容易出错、下一步该做什么。
>
> **维护规则。** 每次交付项目改动前更新本文件。小改动可在 §13 记一条。功能或工程结构变化需同步更新相关章节，记录入口、验证、限制和下一步。提交时带上交接更新，详见 [仓库协作说明](../AGENTS.md)。
> 细节设计的逐步记录在 `ARCHITECTURE.md`（按里程碑和步骤），整体规划在 `ROADMAP.md`。本文件是二者的入口和摘要，冲突时以代码为准，并把本文件改正。
>
> 最后更新于 2026-12-12（0.3.0 Alpha 之后：速写画笔、为已有地图生成地理、地理生成提速、插件系统与[开发手册](PLUGINS.md)）。0.2.5 Alpha 之后的交互状态、多语言目录、AI 传输与存储规模复核见 [工程审查](ENGINEERING_REVIEW.md)。
>
> 版本号在根 `Cargo.toml` 中统一管理，并已同步到 `Cargo.lock`。两个发布标签均指向对应的源码提交。

---

## 1. 当前状态（一屏读完）

| 项 | 状态 |
|---|---|
| 产品 | Atlas Forge：原生、离线的桌面地图创作软件，目标是"专业绘图软件的手感 + 架空世界地图的便利"。 |
| 语言与框架 | Rust（MSVC 工具链）、wgpu、egui/eframe 0.37、imbl 持久化数据结构 |
| 代码规模 | 8 个 crate，约 8.8 万行 Rust（含测试；2026-11-27 统计，278 个源文件） |
| 构建平台 | 只在 Windows 10/11 x64 上构建和运行过；Linux/macOS 未验证；持续集成只跑 Windows |
| 测试 | 0.2.5 Alpha 发布时 433 项通过。0.3.0 Alpha（2026-12-11）全工作区 507 项 Rust 测试通过，7 项计时、取图与基准用例按配置忽略；加入速写画笔后（2026-12-12）513 项通过，8 项按配置忽略；加入地理生成、提速与插件系统后（2026-12-12）536 项通过，13 项计时、取图与界面影片用例按配置忽略。另有 3 项 Python 校验规则测试和 9 份语言包检查。 |
| 里程碑 | M1–M9 完成；M10 Windows 部分完成；M11 主要部分完成；0.2.x 加入创作工作室、世界资料与世界观、行星环境与气候、星图与多体引力、数据可视化、插件与脚本、像素画笔、陆块整体变换、性能录制 |
| 版本 | 工作区源码版本为 0.3.0-alpha，分发 Windows x64 便携包与 SHA-256 校验文件。[0.3.0 Alpha](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.3.0-alpha) · [历史版本](https://github.com/UnknownGlyph/atlas-forge/releases) |
| 工程格式 | `FORMAT_VERSION = 13`（`map_core/src/doc.rs`）；保存时按内容取所需的最低格式，旧工程照常可读（见 §4.8） |
| 仓库 | 公开仓库 https://github.com/UnknownGlyph/atlas-forge（MIT） |
| 最近提交 | 见 `git log`；本报告随每一步一起提交 |

## 2. 构建、运行与检查

### 2.1 环境

- Windows，Rust 1.99（`rustup` 默认 MSVC 工具链），Visual Studio 的 C++ 生成工具。
- 完整检查脚本使用 Python 3 标准库核对翻译目录。仅重新提取源码消息时需要 tree-sitter 与 tree-sitter-rust。
- **所有 cargo 命令都可以通过 `tools\cargo-msvc.cmd`**：rustc 能自己找到已注册的 Visual Studio（或其生成工具）时，它就是普通的 `cargo`；找不到时（Visual Studio 没有在 vswhere 中注册，报错找不到 `link.exe`），把 `vcvars64.bat` 的完整路径写进环境变量 `VCVARS64`，或写进 `tools\local.cmd`（不进 git）：`set "VCVARS64=…\VC\Auxiliary\Build\vcvars64.bat"`。
- 从 Git Bash 调用时写成：`cmd //c "tools\\cargo-msvc.cmd build --release -p map_app 2>&1"`。

### 2.2 常用命令

| 目的 | 命令 |
|---|---|
| 构建应用 | `tools\cargo-msvc.cmd build --release -p map_app`，产物 `target\release\atlas.exe` |
| 全部检查（构建 + 测试 + clippy） | `tools\check.cmd`，结尾打印 `ALL CHECKS PASSED` |
| 再加长时间压力测试 | `tools\check.cmd soak`（32 种子 × 1500 步，数分钟） |
| 单个测试文件 | `tools\cargo-msvc.cmd test --release -p map_core --test curve` |
| 性能基准 | `tools\cargo-msvc.cmd run --release -p map_bench`（说明见 `docs/BENCHMARKS.md`） |
| 只读查询接口 | `target\release\atlas-query <世界.atlas \| --demo \| --test-world> [--request '<JSON>']` |
| MCP 服务器 | `target\release\atlas-mcp <世界.atlas>`（stdio；配置见 `docs/API.md`） |
| 草稿编辑与批量脚本 | `target\release\atlas-script <世界.atlas \| --blank> --file plan.json --out 新.atlas [--steps 目录]`；插件：`--plugin 清单.json --command <id>`（见 `docs/API.md`、`docs/PLUGINS.md`） |
| AI 助手命令行 | `target\release\atlas-agent --blank "<任务>" --provider gemini --out 输出`（密钥只从环境变量读取） |
| 性能录制 | `target\release\atlas-perf record <日志.jsonl> [世界.atlas]`；`atlas-perf report <日志.jsonl> <报告.html>`（见 `docs/PERFORMANCE_RECORDER.md`） |
| 创作与球体基准 | `cargo run --release -p map_bench -- authoring`；`cargo run --release -p map_bench --bin globe_frames -- <工程.atlas>` |

注意：

- 测试一律用 `--release`（有些测试在 debug 下很慢）。
- **`cargo test` 不会重新生成 `atlas.exe`**。改了界面要单独 `build --release -p map_app`，并先关掉正在运行的 `atlas.exe`（否则链接时报"拒绝访问"）。
- Clippy 按当前 Windows 工具链及所选目标报告警告。核对数量时应注明版本、目标与是否纳入本地示例。

### 2.3 环境变量

| 变量 | 作用 |
|---|---|
| `ATLAS_PREFS` | 偏好设置文件路径（默认 `%APPDATA%\AtlasForge\prefs.json`）。手动测试时指向临时文件，避免改到真实设置 |
| `ATLAS_AUTOSAVE_SECS` | 恢复快照间隔（秒），设置后偏好设置里的值不再生效 |
| `ATLAS_DEBUG_PANIC` | 有未保存修改时故意崩溃，用于验证崩溃日志与紧急保存 |
| `ATLAS_PROFILE` | 状态栏显示每帧各部分耗时；叠加运算打印分段耗时 |
| `ATLAS_DEBUG_UI` | （debug 构建）显示 egui 可交互控件的边框 |
| `ATLAS_SOAK_SEEDS` / `ATLAS_SOAK_STEPS` / `ATLAS_SOAK_ONLY` | 压力测试的种子数、每种子步数、只跑某个种子 |
| `ATLAS_FUZZ_SEEDS` / `ATLAS_FUZZ_STEPS` | `map_core/tests/random_ops.rs` 的随机拓扑操作 |
| `WGPU_BACKEND` / `WGPU_ADAPTER_NAME` / `WGPU_POWER_PREF` | 设置后沿用 wgpu 原来的适配器选择；不设时 Windows 优先在兼容显卡上用 Direct3D 12（0.2.3） |
| `GEMINI_API_KEY` 等 | AI 助手与 `atlas-agent` 的密钥，只从环境变量读取或在应用中临时填写（只在内存中） |
| `ATLAS_FILM_OUT` / `ATLAS_TOUR_WORLD` / `ATLAS_TOUR_EARTH` / `ATLAS_TOUR_CAMPAIGN` / `ATLAS_FILM_FFMPEG` | 介绍短片取景（`interface_film::interface_tour`）：输出文件夹、作为大型工程的世界、可选的地球与战役演示工程（不设则跳过对应镜头）、ffmpeg 位置 |
| `ATLAS_BENCH_WORLD` / `ATLAS_FILM_GLOBE` / `ATLAS_FILM_STATIONS` 等 | 离屏取图与逐帧计时（`interface_film::interface_film`），见 §10 的 2026-12-01、12-02 两条 |
| `ATLAS_CLOSE_OFF` | 关闭近景：米级缩放时仍用共享几何，用来对照精度（见 §10 的 2026-12-04） |
| `ATLAS_FILM_WIZARD` | 离屏取图改用新世界向导生成的世界，值为种子 |
| `ATLAS_BENCH_DIR` | `map_bench exit` 写临时工程的文件夹（默认系统临时目录；测冷盘、机械盘时指向那块盘） |
| `ATLAS_WRITE_FIXTURES` | 写兼容性样本（只在新版本格式时用一次，已有样本不得重写） |

### 2.4 运行时的文件位置

- 恢复快照与锁文件：`%LOCALAPPDATA%\AtlasForge\recovery`；崩溃日志：`%LOCALAPPDATA%\AtlasForge\crash`。
- 偏好设置：`%APPDATA%\AtlasForge\prefs.json`（Linux `$XDG_CONFIG_HOME`，macOS `~/Library/Application Support`）。

## 3. 仓库地图

```
crates/
  map_core    数据模型与算法：不依赖 GPU、界面、文件格式（所有规则都在这里）
  map_io      工程文件、交换格式（GeoJSON/Shapefile/CSV）、导出（PNG/SVG/PDF/逐年/地图集）、资料导出、恢复、偏好、剪贴板、云目录副本
  map_render  CPU 端三角化与分块缓存、wgpu 绘制（平面与球体）、相机、参考图底层
  map_app     桌面应用 atlas.exe（egui）：专业界面与创作工作室、工具、面板、动作表……
  map_api     查询（atlas-query）、草稿编辑与脚本（atlas-script）、MCP（atlas-mcp）、插件
  map_ai      AI 助手：服务商适配（Gemini / OpenAI / Anthropic / 兼容端点）、对话，命令行 atlas-agent
  map_perf    性能录制 atlas-perf：采样、后台写入、HTML 报告
  map_bench   性能基准（map_bench、globe_frames）
docs/
  HANDOVER.md            本文件
  ROADMAP.md             整体规划：里程碑 M6–M11、工作流、缺陷清单、质量门槛
  ENGINEERING_REVIEW.md  0.2.3 的工程审查与维护计划（后续顺序与验收以它为准）
  ARCHITECTURE.md        设计记录：ADR 与 M1–M11 每一步的实现说明
  STEPS.md               M8 起各步的详细记录（写到 2026-11-17）
  USER_GUIDE.md / USER_GUIDE.en.md  用户手册（中/英）
  CREATION_WORKSPACES.md 创作工作室、世界观设定、环境生成
  WORLD_BOOK.md          世界资料（文档、事件、附件、独立画板）
  CLIMATE.md / ASTRONOMY.md  行星环境与气候；星图与多体引力
  PERFORMANCE_RECORDER.md    性能录制
  DRAWING.md / API.md / PLUGINS.md  绘图概览；本地 API、脚本与 MCP；插件清单格式
  BENCHMARKS.md          基准方法与实测数据（含 0.2.1、0.2.2）
  PROJECT_BRIEF.md / M3_SUMMARY.md  早期给外部评审的说明（已过时，仅作背景）
  tutorial/ examples/ images/       教程、示例（插件清单等）、README 用图
tools/
  cargo-msvc.cmd   带 MSVC 环境的 cargo
  check.cmd        本地等价于持续集成的检查
  package.ps1      Windows 便携包
  translate_ui.py / localize_ui.py  界面文字的翻译与本地化辅助
assets/            随附字体（Noto Sans SC）、星图数据（Gaia DR3 节选）等
.github/workflows/ci.yml   持续集成（Windows：构建、测试、clippy）
```

### 3.1 `map_core`（核心）

| 文件 | 内容 |
|---|---|
| `doc.rs` | `Document`：拓扑、实体（国家/省/城市/文化…）、分区层、归属历史与年份视图、字段与数值、绘制要素、样式。约 2400 行，是一切的中心 |
| `topo.rs` | 平面拓扑：节点、边（相邻面共享）、面；编辑（切分、合并、移动顶点）；校验 `validate()` |
| `geom.rs` | 经纬度、经度展开（unwrap）、平面算法、球面面积、环绕极点的环（`ring_winding`、`start_at_seam`） |
| `overlay.rs` | 在已有陆地上画多边形（加陆地、扩张、夺取、挖水域）；局部重建并拼回，失败时整体重建 |
| `repair.rs` / `build.rs` | 多边形 → 共享边拓扑（修复模式与严格模式）；日界线、极点、细缝处理 |
| `seam.rs` | 日界线处的精确切分（`split`）、沿任意经线切分（`cut_at`） |
| `history.rs` | 快照式撤销/重做（文档用持久化映射，快照几乎不占内存） |
| `change.rs` | 两个文档状态之间的差异（渲染缓存据此局部更新） |
| `theme.rs` / `stats.rs` / `expr.rs` | 政治图与分级设色、统计、派生指标表达式 |
| `lifespan.rs` | 实体存续期、前身与后继 |
| `area.rs` | 斜线区域（争议、占领…）及其点编辑与布尔运算 |
| `symbol.rs` / `deco.rs` / `broad.rs` / `path_text.rs` | 地图符号、线路装饰（前线锯齿、铁路横线）、粗箭头、沿线文字 |
| `lines.rs` / `copy.rs` / `arrange.rs` | 河流与线路的吸附与延长；复制移动；多要素的移动、旋转、缩放、对齐、分布、剪贴板数据 |
| `features.rs` | 所有绘制要素的统一列表与引用 `FeatureRef` |
| `stack.rs` | 要素图层（代码里叫 group）：显隐、锁定、不透明度、顺序 |
| `curve.rs` | 曲线（贝塞尔）：锚点与控制柄、细分、编辑；文档里按要素 id 保存 |
| `styles.rs` | 命名样式（线路、斜线区域、地图文字、符号的外观）、要素与样式的关联、色板、常用样式预设 |
| `shape.rs` / `redraw.rs` / `trace.rs` | 线条风格（平滑、自然化）、重画国界、沿边界描线 |
| `labels.rs` | 国家名称的线（`LabelPath`：沿国土主轴、最长最宽的平缓曲线）及其增量缓存；名称字号与字距 |
| `layout.rs` / `underlay.rs` / `measure.rs` | 版式、参考图、测量 |
| `index.rs` / `seggrid.rs` | 空间索引 |
| `projection.rs` | 投影（CPU 参考实现，与着色器公式一致） |
| `sample.rs` / `testworld.rs` | 示例世界、测试世界（约 60 国、240 次变化的长历史） |
| `world_book.rs` / `worldview.rs` | 世界资料（文档、事件、地点、附件、独立画板及其链接）；世界观设定（自定义实体类型、属性、关系、模板、数值规则）（0.2.x） |
| `paper.rs` | 独立的平面画板（像素坐标，非地理） |
| `geogen.rs` / `relief.rs` | 为已画好的地图生成地理（陆地高程经河流侵蚀、海底、补充河流、气候），不动任何已画的形状；地形设色（分层设色、自然色、柯本类型、水深）的两张全球图 |
| `environment/` / `climate/` | 环境生成（海拔、水文、生态、资源）与逐月气候模型、参数联动与反向搜索 |
| `star_chart.rs` / `star_chart/` | 星图：本恒星系、地月系、银河系（Gaia 节选）；`gravity.rs` 多体引力（自适应 Dormand–Prince RK5(4)） |
| `visualization.rs` | 数据可视化（柱状、曲线、散点、关系网、剖面等）的数据准备 |
| `pixel_art.rs` | 彩色像素标志（0.2.3，格式 11） |
| `land_move.rs` | 陆块整体移动与缩放：多块刚性移动、保留共享边界与历史，拒绝相交、越极与破坏配准（0.2.3） |
| `diplomacy.rs` / `playback.rs` / `focus.rs` / `guides.rs` | 外交关系；时间播放；局部视图；地理参考线 |

### 3.2 `map_app`（界面）

| 文件 | 内容 |
|---|---|
| `app.rs` | `App` 状态、每帧流程（`ui()`）、文件操作、`edit()`/`begin_pending()`/`end_pending()`（所有修改与撤销的入口） |
| `view.rs` | 地图视图（平面与球体）、`Tool` 枚举、导航、各工具的输入分发、叠加绘制 |
| `actions.rs` | 动作层：一张表生成菜单、快捷键、命令面板、右键菜单、快捷键一览 |
| `toolbar_ui.rs` | 左侧图标工具栏、顶部选项栏 |
| `select_ui.rs` | 选择模型（多选、框选、整组拖动）、剪贴板、变换面板 |
| `layers_ui.rs` / `features_ui.rs` | "图层"标签：图层栈与要素列表 |
| `curve_ui.rs` | 钢笔工具、曲线锚点与控制柄编辑、曲线面板 |
| `fonts_ui.rs` | 把文档用到的字体加载进 egui（`sync_fonts`、`font_family`），字体选择器 |
| `styles_ui.rs` | 样式库与色板（"样式"标签顶部）、要素面板里的"样式"一行、选项栏的样式选择、吸管工具、复制/粘贴样式 |
| `draw_ui.rs` / `brush_ui.rs` / `reshape_ui.rs` | 绘制陆地/湖泊/切分/重画（草稿、吸附、描线、后台运算）、画笔涂抹、边界风格化 |
| `river_ui.rs` / `area_ui.rs` / `symbol_ui.rs` / `annotation_ui.rs` | 各类要素的绘制、编辑与面板 |
| `label_ui.rs` | 国家名称：把字形网格弯到线上（平面图）或画在球面上（球体），避让、光晕；标注工具与国家的标注面板 |
| `zoom_motion.rs` / `label_fade.rs` / `map_detail.rs` | 两种视图的缓动缩放与飞行；名称的显隐过渡与摆法记忆；各级细节的出现阈值与过渡、城市与线路的显示强度 |
| `frame_replay.rs` / `interface_film.rs` | 不开窗口逐帧驱动真正的界面（测试与帧时间）；把界面离屏画成图片的手动工具（需要显卡） |
| `panels.rs` | 右侧检查器各标签、导出窗口 |
| `shell_ui.rs` | 偏好设置、最近文件、开始窗口、历史面板、状态栏 |
| `timeline_ui.rs` / `lifespan_ui.rs` | 时间轴、存续期 |
| `autosave.rs` / `crash.rs` | 自动恢复快照、崩溃日志与紧急保存 |
| `layout_ui.rs` / `underlay_ui.rs` / `measure_ui.rs` | 版式与地图集、参考图、测量 |
| `studio_ui.rs` / `studio_ui/finder.rs` | 画布优先的浅色创作工作室（与专业界面同窗口热切换，`Ctrl+Alt+F10`）：浮动工具条、画板切换、项目内查找（`Ctrl+F`）、视角与时间轴控件 |
| `book_ui.rs` / `worldview_ui.rs` | 世界资料库、世界观设定 |
| `environment_ui.rs` / `climate_ui.rs` / `star_map.rs` / `visualization_ui.rs` | 环境、气候、星图、数据可视化面板 |
| `ai_ui.rs` / `plugin_ui.rs` / `replay_ui.rs` | 应用内 AI 助手（地图属性栏下方）；插件管理器（安装、风险与权限、冲突检测、允许与指纹、后台运行与草稿预览、钩子、插件快捷键、菜单与命令面板项、插件样式）；脚本步骤回放 |
| `geography_ui.rs` | 「生成地理」窗口、地形设色两张图的后台生成（按地图形状表的指针判断是否过期）、地图左下角的图例、样式面板里的设色控件 |
| `pixel_ui.rs` / `land_move_ui.rs` / `label_boxes.rs` | 像素画笔、陆块整体变换、标签碰撞的屏幕网格（0.2.3） |
| `perf_ui.rs` / `shutdown.rs` / `windows_app.rs` | 性能检测面板与 F8 标记、关闭流程（先关窗口再并行收尾）、Windows 输入与适配器选择 |
| `tutorial_ui.rs` / `wizard_ui.rs` / `self_test.rs` | 创作教程、新世界向导、`--self-test` |

### 3.3 其他 crate

- `map_render/gpu/glass.rs` + `glass.wgsl`：创作工作室工具条的"玻璃"材质（采样低分辨率海陆底图、实时模糊与混合；"减少透明度"时改用实色）。
- `map_render/tess.rs`：面三角化（按 30° 分块缓存）、边线分类（海岸/国界/内部线）、河流线、选中外框；`gpu.rs` 绘制；`camera.rs` 平面与球体相机（CPU 与着色器一致）。
- `map_io/fonts.rs`：本机字体列表（只读字体文件的名称表与字符表）与按族名加载；`map_io/scene.rs`：导出用的矢量场景（PNG 与 SVG 共用）；`png.rs`（tiny-skia 光栅化）、`svg.rs`；`project.rs`（`.atlas` = MessagePack + lz4）；`batch.rs`/`atlas.rs`（逐年与地图集）；`recovery.rs`、`prefs.rs`、`clip.rs`。
- `map_api`：`queries.rs`（世界摘要、实体、某地是谁的、两年之间的变化、统计表、要素列表、检查）、`preview.rs`（与数据一致的预览图）、`edits.rs`（草稿上的编辑）、`automation.rs`（能力登记 `automation.capabilities`、批处理与整批回滚）、`mcp.rs`、`plugin.rs`（插件清单 schema 2、权限与风险、冲突检测、版本要求、安装与指纹、声明式命令与外部程序协议的运行）。
- `map_ai`：`providers.rs`（各服务商请求与返回的映射）、`conversation.rs`（对话与工具调用，只能用草稿工具白名单）。
- `map_perf`：`lib.rs`（采样与后台写入）、`system.rs`（CPU、内存、I/O、显存计数器）、`report.rs` + `report.html`（报告；每条曲线最多约 14,000 个图点）。
- `map_io` 新增：`checkpoints.rs`（命名保存点与按步数/时间自动保存）、`cloud.rs`（OneDrive、坚果云本地同步目录中的版本副本）、`dossier.rs`（资料导出 TXT/MD/DOCX/PDF/HTML）、`model.rs`（OBJ/GLB/glTF 模型附件）、`gaia_csv.rs` / `chart_csv.rs`。

## 4. 核心概念与数据模型

### 4.1 文档（`map_core::doc::Document`）

字段（都在 `doc.rs` 的 `pub struct Document`）：

- `topo`：拓扑。`faces` 里 `FaceId(0)` 是 `BACKGROUND`（外部的海或陆地）。面有 `kind`（陆地/水域）、外环与洞；边的 `left`/`right` 是两侧的面。
- `entities`：国家、省、城市、文化等。`kind`、`layer`（属于哪个分区层）、`parent`、存续期、颜色……
- **归属与年份**：`owner_base` + `owner_changes`（每个面的归属历史：某年起归谁），`kind_base` + `kind_changes`（某年起是陆地还是水域）；`year` 是当前查看的年份（`None` = 最新状态）；`owner` 是**当前年份的视图**，由 `refresh_owner()`（全部）或 `refresh_face_owner()`（一个面）从历史算出。两者必须遵守同样的规则（水域无主、实体不存续则无主）。
- `layers` / `active_layer`：分区层（政治、文化、宗教比例层……），每层有自己的归属记录；`POLITICAL` 是政治层。
- `fields` / `values`：数据字段与（可随年份变化的）数值。
- 绘制要素（都是"版式"，不随年份变；符号与区域可设显示年份范围）：`rivers`（河流与线路，`LineFeature.route` 有值即线路）、`annotations`（地图文字）、`symbols`、`areas`（斜线区域）。键都是 `LineId`，从 `topo.alloc()` 取号，与拓扑共用一个计数器。
- `locked`：锁定的要素；`groups` / `group_of`：要素图层；`curves`：曲线；`styles` / `style_of` / `swatches`：命名样式、要素与样式的关联、色板。**这些都是按要素 id 放在文档上的旁表，而不是加在要素结构里**——要素结构有几十处直接构造（`LineFeature { … }`），加字段要改遍全工程，旁表则对旧文件、旧代码都透明。新增同类属性时沿用这个做法。
- `style`（含国家名称字体 `label_font`/`label_bold`）/ `theme` / `layouts` / `underlays` / `meta`。地图文字 `Annotation` 有自己的 `font`/`bold`。

新增字段必须：`#[serde(default)]`（旧工程读得出）、在 `Document::new()` 里初始化、考虑撤销（文档整体快照，自动支持）、考虑 `features` 被删除时清理旁表（见 `arrange::delete_features`）。

### 4.2 修改与撤销

- 界面里的一切修改都走 `App::edit(label, |doc| …)`：成功则成为一步撤销，失败则文档原样恢复并在状态栏报错。它还负责把新增的要素放进"当前图层"。
- 拖动这类持续的修改用 `begin_pending(label)` … 每帧直接改 `self.doc` 并设 `pending.changed = true` … `end_pending()`，整个拖动是一步撤销。
- 文档用 `imbl` 持久化映射，克隆是 O(1)，快照撤销几乎不占内存；`History` 有步数与内存上限。

### 4.3 绘制与渲染

- 地图底图（面填充、海岸/国界线、河流）由 GPU 绘制，`map_render::tess::SceneCache` 按 `ChangeSet` 局部更新；状态栏"更新 x ms"即这一步。
- 绘制要素（线路、区域、文字、符号、图层里的河流）和所有交互叠加（选中框、草稿、锚点）由 egui 画笔在 GPU 图层之上绘制（`view.rs::draw_overlays`）。
- 导出不读屏幕：`map_io::scene::build_scene` 从文档重新生成矢量场景，PNG 与 SVG 共用。
- **所有线条在经纬度平面上是直线段**（展开经度后线性插值），平面图与球面都按这个约定画。曲线也是在这个平面里的贝塞尔曲线。

### 4.4 时间（年份）语义

- 选定年份时的编辑默认"从该年起生效"，更早的年份不变；不选年份时修改所有年份共用的状态。
- 原则：**优先保证语义一致、兼容旧项目、不错误覆盖历史数据；不要为了增加配置而让普通操作复杂。** 没有年份的地图必须照常工作。
- 详细规则见 `ARCHITECTURE.md` 的 ADR-7 与 M3、M4 各步。

### 4.5 叠加运算（画陆地等）

`overlay::apply(doc, ring, intent)`：只重建被多边形碰到的陆地面，再拼回未动的拓扑（`apply_local`）；遇到无法安全拼接的情况（触及湖泊、围出内海……）退回整体重建（`apply_whole`），报告里写明原因。重建都经过 `repair::repair_strip`（条带坐标，日界线两侧分开）→ `build::build_with`。日界线、极点、内海、细缝都有专门处理和测试。

### 4.6 选择、图层、曲线、样式（M6–M7 新增的四个模型）

- **选择**（`select_ui.rs`）：`App::picked`（选择工具下选中的要素集合）加上各工具面板正在编辑的那一个，合起来是 `selection()`。按下时的修饰键记在 `press_mods`（快速单击时松开那一帧 Shift 可能已经放开）。
- **图层**（`stack.rs`、`layers_ui.rs`）：不在任何图层的要素最先绘制、顺序与以前相同，然后各图层自下而上；隐藏的图层不绘制、不导出、不能拾取；锁定的不能选中。`Document::pickable(f)` 是"能否在地图上选中"的唯一判断。
- **曲线**（`curve.rs`、`curve_ui.rs`）：见 §10。要点：**曲线是源，要素的点是派生的**（`pts`/`ring` = `curve.flatten()`）；直接改点的操作必须调用 `Document::points_changed(id)`（把它变回普通线），移动、旋转、缩放、复制必须同时变换曲线并用 `set_curve` 重新细分。
- **样式**（`styles.rs`、`styles_ui.rs`）：见 §10。要点与曲线同一个思路：**外观仍存在要素自身的字段里**（线路的 `route`、区域的颜色与图案、文字的字号……），关联了样式的要素，其外观始终等于样式的外观；渲染、导出、查询都不用知道样式的存在。改样式用 `update_style`（写回全部关联要素）；界面每帧调用 `settle_styles()`：若某个关联要素的外观被它自己的面板改了，就把这个改动推给样式和其余关联要素（"改一个即改全部"；只想改一个先"脱离样式"）。没有关联样式的要素（包括所有旧工程的要素）就是"本地样式"，行为与以前完全相同。

### 4.7 动作层

`actions.rs` 的 `table()` 列出全部命令（名称、菜单、快捷键、说明）；`can()` 决定是否可用，`run()` 执行。菜单、快捷键、命令面板（Ctrl+K）、画布右键菜单、快捷键一览（F1）都从这张表生成。**新命令只需加一行并在 `can/run` 里处理**；表的自检测试会检查快捷键不重复、每个工具有动作且按键一致。

### 4.8 工程格式版本（0.2.x）

`map_io::project` 保存时按内容决定写入的格式号，只用到旧功能的工程仍写旧格式，所以旧版程序能读的文件不会无故升版；读取时版本高于 `FORMAT_VERSION` 则拒绝。各版本引入的内容（据各专题文档）：

| 格式 | 内容 |
|---|---|
| 2 / 3 | 气候数据 / 自定义星图 |
| 5 | 含世界资料（画板集合）的工程至少写 5（据 `project.rs`） |
| 6 | 平面画板、外交关系 |
| 7 | 多体系统配置、天体模型引用 |
| 8 | 世界观、环境、可视化 |
| 9 | 实色笔触 |
| 10 | 轨道方向与 J₂ |
| 11 | 像素标志（0.2.3） |
| 12 | 平滑边界（边的 `smooth` 标记） |
| 13 | 城市平面（街道、地块、建筑） |

新增需要新格式的内容时：提升 `FORMAT_VERSION`，在 `content_version` 中只对用到新内容的工程返回新号，并在 `map_io/tests/compat.rs` 加样本（`ATLAS_WRITE_FIXTURES`，已有样本不得重写）。

## 5. 必须一直成立的不变式

压力测试（`map_io/tests/soak.rs`）每一步都检查这些；新功能如果引入新的不变式，也要加进去。

1. `topo.validate()` 通过：边两侧不是同一个面、环闭合且方向正确、边界不相交……
2. 每个面面积为正，各面之和不超过球面。
3. 年份视图 `owner` 等于完整刷新的结果；实体的 `parent` 亦然。
4. 水域无主；拥有土地的实体在该年存续；历史记录不引用不存在的面或实体。
5. 比例层每个面的份额之和不超过 100%。
6. 在某年做的修改不改变更早年份的任何面积（所有分区层）。
7. 保存再读取得到同一个世界；导出与标注不崩溃。
8. 撤销全部步骤回到初始世界。
9. 每条曲线都属于一条存在的线或区域，且该要素的点恰好是曲线的细分结果。
10. 每个样式关联都从一个存在的要素指向一个存在的样式，且该要素的外观等于样式的外观。

## 6. 约定与容易踩的坑

**代码与文件**

- 很多源文件是 **CRLF** 换行。用脚本改文件时先统一成 `\n`，改完再还原，否则字符串匹配会失败（这在开发中多次出现）。
- 注释与文档用中文写用户可见的内容，代码注释多为英文；界面文字全部中文。
- 新增 `Tool` 时要改：`view.rs` 的枚举、`ALL`（数组长度）、`key()`、`label()`、`help()`、`tool_input` 及其他 `match self.tool` 的分支；`toolbar_ui.rs` 的图标和分组分隔位置（`matches!(i, 1 | 6 | 8 | 15)`）；快捷键不能和动作表冲突（自检测试会报）。
- 新增文档字段见 §4.1。

**egui 0.37 的行为**

- Ctrl+C/X/V 以 `Event::Copy/Cut/Paste` 送达，不是按键事件（`select_ui::clipboard_events`）。
- 快速单击时，松开那一帧修饰键可能已经放开：用按下时记下的 `press_mods`。
- 面板里有一段会出现/消失时，**其后控件的 id 会变，键盘焦点会跳到别的控件**（曾导致回车删掉了 45 个要素）。会出现或消失的段落用 `ui.push_id(...)` 包起来，列表行用稳定的 id（如图层 id）。
- 文本框有焦点时，Ctrl+A/Z/Y 属于文本框，动作层已跳过它们（`text_chord`）。
- 界面字体里没有"✓""▾"等部分符号，会显示成方框；用文字或"…"（"▲▼"可以显示）。
- `ComboBox` 默认"点击任意处即关闭"：弹出层里有输入框时用 `.close_behavior(PopupCloseBehavior::CloseOnClickOutside)`，选中项后 `ui.close()`。
- 字体：每个用到的字体注册为独立的 `FontFamily::Name`，换字体集合要 `ctx.set_fonts`（重建字形图集），所以只在集合变化时做；界面字体缺字符时显示方框。
- 文字弯曲：`galley.rows[i].visuals.mesh` 的顶点相对于行（加 `rows[i].pos`），纹理坐标是字形图集的像素，要除以 `ctx.fonts(|f| f.font_image_size())`；每个字是 4 个顶点。图集会在一帧中途变大，所以先排版所有文字再读大小，变了就再画一帧（`label_ui`）。
- `double_clicked()` 在第二次单击的那一帧为真，同一帧 `clicked()` 也为真；第一次单击照常触发 `clicked()`。

**几何**

- 经度跨日界线：用 `lon_delta`/`unwrap_path` 展开；拓扑内部在 ±180 条带里工作，±180 两侧是不同的点。
- 布尔运算（`geo` 库）会把坐标舍入到约 1e-8°：`overlay::on_seam`、`at_pole` 把它们收回到日界线与极点上，`repair` 再吸附回精确顶点。
- 平面贝塞尔曲线在球面旋转下不是不变的：旋转曲线的控制点后必须重新细分，不能直接旋转细分出的点。
- **名称显隐**：会被放弃的名称也要在本帧 `offer(…, 0.0, …)`，并且在完全看不见之前继续排版；只要在 `continue` 之前漏掉 `offer`，它就会在下一帧突然消失（写这一步时两次踩到）。`Detail` 的阈值、`visible`（≥ 0.5）与 `opacity` 是两套：拾取用前者，绘制用后者。
- JSON 往返可能改变浮点数最后一位；比较时用容差（工程文件用 MessagePack，精确）。
- **`HashMap`/`HashSet` 的遍历顺序每次运行都不同**。会影响输出的地方（导出、溶解边界的起点）必须先排序；`Document::dissolve_faces` 曾因此让同一个世界导出的 SVG 每次不同（M7 第五步已修）。世界生成的轮廓追踪、自动划分的追踪都用 `BTreeMap`。
- **布尔运算会把坐标舍入约 1e-8°**：叠加运算把输出吸回被切的面原来的顶点和所画多边形的顶点（`RepairOptions.prefer`、`overlay::exact_corners`，极点与日界线附近除外）。新的重建路径也要传入这些点，否则边界每画一次就漂移一点，之后沿它画的多边形会留下细缝。
- **面的 `rev` 是进程内唯一的几何版本号**（面积缓存的键），不是内容：同一个世界在同一进程里生成两次，`rev` 必然不同；读文件时也会重新编号。比较两个文档前先把 `rev` 清零（`map_io::project::without_revs`、`map_core/tests/worldgen.rs`）。

**测试与验证**

- 不写假测试结果；测不到的地方明确写"未验证"。
- 手动界面验证时用 `ATLAS_PREFS` 指向临时文件，测试窗口不要置顶，不要盖住使用者的其他窗口。
- 改了界面后，先 `build --release -p map_app` 再启动；`atlas.exe` 在运行时无法链接。
- 测试并行运行，界面语言是全局状态（`i18n::set`）：测试里不要读已经翻译的文字（用 `source_label`、`source_help`、`source_name` 等原文），否则会与切换语言的测试互相干扰——本机碰不到、GitHub 上碰到过。
- 测试程序所在的目录随 cargo 版本变化（较新的 cargo 放在 `target\release\build\<crate>\<hash>\out`）：按程序位置找文件时要一直向上找，不要假定层数。

## 7. 质量门槛与工作方式

- 每一步：功能 + 自动测试（核心逻辑必须有）+ 界面实测（能测的都测）+ `tools\check.cmd` 全绿 + 文档（`ARCHITECTURE.md` 一节、`ROADMAP.md` 进度、必要时 `DRAWING.md`/`API.md`）+ 本交接报告 → 一个提交。
- 提交信息英文，说明做了什么、为什么；结尾带协作者署名行。
- 拓扑、叠加、年份相关的改动之后跑一次深度压力测试：`ATLAS_SOAK_SEEDS=64 ATLAS_SOAK_STEPS=1500`（约 5–7 分钟），失败时会把出问题前的世界存到临时目录并给出文件名，可用 `ATLAS_SOAK_ONLY` 复现。

## 8. 测试体系

| 位置 | 内容 |
|---|---|
| `map_core/src/*`（单元测试） | 拓扑、几何、叠加、修复、撤销等的基础用例 |
| `map_core/tests/*.rs` | 按功能分文件：`overlay_years`（按年份绘制）、`owner_view`、`inner_sea`、`polar`（极地陆地）、`random_ops`（随机拓扑操作）、`arrange`（多要素变换）、`stack`（图层）、`curve`（曲线）、`styles`（样式）、`labels`（国家名称的线）、`lifespan`、`shares`、`theme_scale`、`areas`、`routes`、`symbols`、`text`、`worldgen`（新世界生成，含同种子同结果）、`partition`（自动划分）、`roads`（道路与旅行）、`name_styles`（按文化的名称风格）… |
| `map_io/tests/placement.rs` | 版式视图：图面要素的框与移动、插图在三种格式中 |
| `map_io/tests/soak.rs` | 随机创作压力测试（22 种随机操作，包括绘制、归属、切分合并、存续期、比例层、极地、曲线、样式、局部视图、自动划分；出问题时保存出问题前的世界），每步检查 §5 的不变式 |
| `map_io/tests/fonts.rs`、`map_io::fonts` 单元测试 | 字体列表的解析；导出中的字体（SVG 写字体名、缺失字体回退、指定字体改变 PNG） |
| `map_io/tests/appearance.rs` + `fixtures/appearance/` | **导出图像回归**：v1 样本世界（最新与 1500 年）和示例世界导出的 PNG 逐像素比较（容许极少量舍入差），v1 的 SVG 逐字节比较。参考图在样式系统之前用旧代码生成；故意改变外观时手动删掉参考图并在提交里说明，再用 `ATLAS_WRITE_FIXTURES=1` 重写 |
| `map_io/tests/compat.rs` + `fixtures/` | 旧版本工程文件必须读出同样的世界 |
| `map_io/tests/layers.rs`、`workflow.rs` | 导出中的图层；完整工作流 |
| `map_render` 单元测试 | 边线分类、日界线切分、极地陆地不画通往极点的线 |
| `map_api/tests` | 查询与 MCP |
| `map_app` | 约 25 项：动作表自检、气候面板、标签碰撞网格对照（`label_boxes`，`--include-ignored` 跑性能对照）等；界面主要靠手动验证 |

## 9. 进度

- **0.2.x（2026-11-20 至 11-21，据发布说明与提交信息）**：
  - **0.2.0**：命名保存点与自动保存；五国区域示例；政治层逐级深入辖区；世界资料与独立画板；二维/三维共用区划，球体拖动简化；星图（本恒星系、地月系、银河系）；行星环境与气候；AI 助手多服务商；`atlas-script`、插件。
  - **0.2.1**：创作工作室（`Ctrl+Alt+F10` 热切换）；AI 助手停靠；世界观设定；全球与局部环境生成；数据可视化；时间播放与 H.264 视频；OneDrive/坚果云版本副本；环境与图表后台求值。
  - **0.2.2**：两套界面同窗口热切换；AI 助手移到地图属性栏下方；脚本步骤回放（`atlas-script --steps`）；资料删除可撤销；家族谱系、人物关系网、国家矿产模板；实色笔触；默认保存、恢复与缓存目录可设；放大地图时只生成视野附近的图案（缩放最慢帧 188 ms → 13 ms）。
  - **0.2.3 Alpha**：多陆块整体移动与缩放、彩色像素画笔、性能录制 `atlas-perf`；改进多体引力、窗口关闭、Windows 输入与显卡选择、密集标注的碰撞查询；工程审查（`ENGINEERING_REVIEW.md`）。
- **0.2.3 之后（2026-11-22，随 0.2.4 发布）**：创作工作室重做三步——
  1. 打开画布，渲染实时玻璃效果（`map_render::gpu::glass`）。
  2. 任务控件与项目查找（`studio_ui/finder.rs`）。
  3. 布局与玻璃控件打磨；"减少透明度"写进偏好设置（`map_io::prefs`）；`CREATION_WORKSPACES.md` 与 README 随之更新。
- **M1–M5**：拓扑与编辑、年份与历史、数据与专题、导出、测试世界与性能、只读查询与 MCP。详见 `ARCHITECTURE.md`。
- **M6（完成）**：归属视图缺陷、压力测试、按需重绘（空闲 CPU 约 1%）、崩溃日志与紧急保存、兼容性样本、持续集成配置（未运行）、动作层、统一选择与多选、偏好设置与最近文件、开始窗口、历史面板、状态栏、空格平移、图标工具栏与选项栏、包围极点的陆地。
- **发布**：v0.1.0-alpha（2026-11-17），公开仓库 https://github.com/UnknownGlyph/atlas-forge，MIT。
- **M11（主要部分完成）**：草稿上的编辑、MCP 写工具（26 个工具）、`map_ai` 助手与 `atlas-agent`、应用内 AI 助手；Gemini 与 DeepSeek 各完整实测一次。
- **M10（进行中，Windows）**：随附字体 Noto Sans SC、自检与打包、自动备份、启动失败提示、英文界面（命令、菜单、工具）、文件关联、中英文用户手册。
- **M9（完成）**：名称生成器、自动配色、自定义纪年、事件时间线与编年表、新世界向导（大陆、国家、河流、首都、随机历史）、地形与晕渲、自动划分（新国家或省，预览后应用）、道路与旅行、按文化的名称风格。
- **M8（完成）**：地图主题（四套）、国家颜色色调、海岸晕带；PDF 导出；视图上的比例尺与指北针；导出范围预览；所见即所得的版式视图（拖放图面要素、插图框）；大世界的帧时间；山地与森林的区域图案和沿线装饰。
- **M7（完成）**：
  - 完成：多选、剪贴板（可跨窗口）、旋转/缩放/对齐/分布、锁定、历史面板、图层面板、曲线与钢笔工具、样式系统（命名样式、色板、吸管、复制/粘贴样式）、字体、国家名称沿国土弯曲与球面贴合、局部视图、**填充桶、按属性选择、智能吸附**。
  - 未做（P2 或并入后续）：套索选择、隔离编辑、压感；国家/城市/参考图并入同一个选择模型和图层栈；底图（海岸、国界、河流）仍是一套全局设置，没有做成可切换的"地图主题"（M8）。

## 10. 0.2.5 Alpha · 运行时性能与稳定性

### 2026-12-12 · 插件：管理器、外部程序、冲突检测与风险、开发手册

- **定位**：把 0.2 的“本地插件”（只读一份清单、运行一串请求）扩成完整的插件系统。插件可以加命令、快捷键、菜单项、命令面板项、地图样式和打开/保存时的自动运行；命令可以是声明式请求，也可以是任意语言的外部程序。所有修改仍先成草稿，确认后一步撤销；插件不能写文件。开发手册：[PLUGINS.md](PLUGINS.md)。
- **入口**：「工具 → 插件…」（`Act::Plugins`，原“本地插件…”），「工具 → 插件命令」子菜单，命令面板（“插件 › 位置 › 名称”），插件自己的快捷键；`atlas-script --plugin … [--allow-program yes]` 与 `atlas-script --plugin-check 路径…`。
- **清单**（`map_api::plugin::Manifest`，`SCHEMA = 2`）：`id`、`name`、`version`、`atlas`（版本要求）、`requires`、`conflicts`、`permissions`、`commands`（`requests` 或 `program`，`parameters`、`shortcut`、`menu`）、`hooks`、`contributes.styles`；`deny_unknown_fields`。schema 1 经 `automation::Plugin` 读入并按所用操作推断权限。`validate` 检查标识、版本、二者择一、未知操作（`mcp::operations()` 之外）、写文件的操作、权限是否声明、参数引用、快捷键写法、钩子命令的参数都有默认值。
- **权限与风险**：`read`（默认）、`edit`、`delete`（`edit.delete`、`edit.remove_urban`、`edit.generate_world`、`edit.generate_geography`）、`program`、`hooks`；`op_class` 分类，`op_scope` 记每个修改写到地图的哪一部分。`Manifest::risk()`：运行外部程序为极高；钩子或删除/替换为高；修改草稿为中；只读或只给样式为低；每级带原因。
- **冲突检测**（`plugin::check(&[Installed], atlas_version, &[Reserved])`）：重复 id、Atlas 版本、缺少依赖、依赖版本、依赖被停用、声明的冲突、与程序快捷键相同（`Reserved` 由动作表生成）、插件之间快捷键相同、菜单位置同名、样式同名、同一事件的钩子写同一部分地图。界面另加 `untrusted`（需允许）与 `changed`（允许后文件变了）。错误会阻止该插件运行；冲突的快捷键对双方都不生效。
- **外部程序协议**（`PROTOCOL = 1`，`run_program`）：在插件文件夹里启动，环境变量 `ATLAS_PLUGIN_ID`、`ATLAS_PLUGIN_DIR`、`ATLAS_VERSION`、`ATLAS_PROTOCOL`；先写一行问候（协议、版本、插件、命令、已填默认值并校验的参数、权限、世界名），之后程序每行一个请求、宿主每行一个回答（`automation::request`，即与 `atlas-script` 相同）；`plugin.progress`、`plugin.log`、`plugin.done` 不需回答。每个请求按权限检查，未声明的回答 `forbidden`，写文件的一律拒绝。超时（默认 120 s，最多 3600 s）、取消、请求数上限、单行 64 MB 上限时终止程序；保留标准错误输出的最后 64 KB。失败时草稿整个丢弃。
- **信任与指纹**：指纹是清单和插件文件夹全部文件的 SHA-256（`plugin.rs` 自带实现，有标准测试向量）。运行程序或钩子的插件须经确认框允许（列出风险、原因、完整命令行和指纹），允许记在 `Prefs.plugin_trust`（id → 指纹）；停用记在 `Prefs.plugins_off`；两个字段都是 `serde(default)`，旧版本忽略。每次运行程序前在后台线程里重新计算指纹，与允许时不符就不运行。
- **安装**：插件文件夹为偏好设置文件旁的 `plugins`（`plugin_ui::plugin_folder`，跟随 `ATLAS_PREFS`）；启动后在后台 `plugin::scan`。`plugin::install` 复制插件文件夹（不跟随链接，最多 8 层），拒绝把已安装的插件装到自己身上、拒绝含插件文件夹的源文件夹、拒绝超过 5000 个文件或 512 MB 的文件夹；单独的 `.atlas-plugin.json` 装成 `<id>/plugin.json`。移除只删插件文件夹之内的文件夹，先确认。
- **运行与草稿**：一次一个命令，其余排队；后台线程在地图副本上 `plugin::run`，进度与取消在窗口里；结果带 `WorkContext` 与原文档，地图变了不能应用。从快捷键、菜单、命令面板运行时用默认参数，缺默认值则打开窗口填写。
- **钩子**：`open`（打开工程、新建地图之后）与 `save`（保存成功之后）。只运行已启用、无错误、已允许的插件；插件尚未读完时事件先记下，读完再补跑。钩子的修改成为“自动运行提出的修改”，查看后才应用；只读结果写到状态栏。
- **样式**：`contributes.styles` 是部分样式，经新的 `edit.set_style` 应用（JSON 合并补丁到序列化的 `Style`，未知字段报错并列出可用字段，返回完整样式与改动的字段；MCP `edit_set_style`，工具数 54）。
- **示例**：`docs/examples/plugins/` 下 `capitals`（Python 外部程序，只用标准库：给没有首都的国家设首都，进度、日志、快捷键、菜单位置）、`physical-map`（声明式：生成地理并换样式，两种样式）、`save-check`（保存后运行合理性检查的钩子）；旧的 `create-city.atlas-plugin.json`（schema 1）保留。便携包把它们放在 `示例\插件`（`tools/package.ps1`）。
- **验证**：`map_api::plugin` 单元测试 5 项（SHA-256 标准向量；版本要求与快捷键写法；清单校验、权限推断与风险等级；冲突检测各类；请求列表全部成功或整体回滚）；`map_api/tests/plugins.rs` 4 项（示例互相不冲突且风险等级如预期、安装后指纹不变、改一个文件指纹即变、单文件清单的安装；声明式命令生成自然地理图、参数类型不符不执行；外部程序在权限内读写草稿、无权限时得到 `forbidden` 且地图不变、写文件被拒、中途失败回滚、超时与取消、非 JSON 行与找不到程序；`edit.set_style` 的合并、未知字段与类型错误）；`map_app` 的 `plugins_are_found_checked_allowed_run_and_applied`（子进程里的完整程序：从插件文件夹读出、与程序快捷键冲突的不生效、声明式命令一步应用、钩子未允许不运行、允许后提出修改而不自行应用、停用后不运行、文件改变后需重新允许、插件样式、移除）与 `shortcuts_are_read_as_egui_reads_keys`。手动：`interface_film::plugin_manager` 在离屏界面里拍下管理器、草稿预览、允许确认框与命令面板；`atlas-script --plugin-check` 检查示例；手册里的入门示例、Python 与 Node.js 示例都按原文运行过。
- **限制**：外部程序不在沙箱里，只限制它对地图的请求；插件不能加绘图工具、面板或自定义绘制；钩子只有打开和保存；参数表单只有五种类型；风险、冲突说明与插件文字只有中文；没有在真实窗口里用鼠标操作过（只有离屏界面和自动测试）；macOS 上 Ctrl 读作 Cmd 未验证。

### 2026-12-12 · 地理生成与地形设色提速

- **结果**（示例世界，本机 Release）：标准网格（1/4 度）生成 1.80 s → 0.60 s，精细网格（1/8 度）8.0 s → 2.1 s；自然色设色图（精细）0.56 s → 0.10 s。`GeoReport.phases` 记录各阶段耗时；`geogen::timing::timing`（忽略的手动测试，`-- --ignored timing --nocapture`）打印两种网格的分阶段时间和单次汇流的时间。
- **做法**：
  - `erosion::Ring`：每行算一次 8 个邻格的距离与格面积，替代每步的余弦与开方；测试逐格核对与 `Globe::around` 相同（后者只留作测试参照）。
  - `erosion::routing`：地面没有洼地（每格都有更低的邻格或靠海，河流侵蚀的稳态必然如此）时跳过优先队列填洼，并行求最陡下游；否则仍填洼。下游优先的次序改为从河口沿汇流树广度优先（线性），不再按高度排序。堆元素打包为一个 u64（f32 高度位 + 格号）。单次汇流（精细网格、235 万陆格）：有洼地约 0.7–0.9 s，无洼地约 65 ms。
  - `erosion::carve`：每格的抬升项并行计算后沿网络累加；99.9% 分位用 `select_nth_unstable`；`Spec.measure = false` 时跳过凹度、Hack 指数与高度统计（生成地理不用）。
  - `geogen`：`par_map`（按行分块、原子计数领取，结果与线程数无关）用于抬升、平滑、海底；海岸两侧距离与陆块标记三路并行；洋中脊距离在侵蚀期间的独立线程里算；到已画河流的距离只算到有影响的范围；高度分布的 γ 二分改在 4096 级直方图上做。
  - `relief::rasters_of` 逐格并行；`water_mask_of` 只按形状表求，同一面的连续格只查一次面类型；界面里设色图的键从历史代数改为形状表指针，不动形状的编辑不再重画。
- **结果变化**：无洼地时汇流按真实地面而不再加 1e-3 m 的抬升，所以同一种子生成的地形与提速前略有不同（测试检查的是性质，不是具体数值）；导出的示例图已重新目视检查。

### 2026-12-12 · 为已有地图生成地理：地形、海底、河流、气候与标准地图设色

- **定位**：与新世界向导、套索、速写画笔这类辅助创作的生成分开。这里不加陆地、不改形状，只为已经画好的地图补上自然地理；海岸、湖泊、国界、已画的河流与线路一律不动（测试逐格核对陆海符号与面数）。
- **入口**：「工具 → 生成地理…」（`Act::Geography`；纸面地图不可用），创作工作室「环境」页顶部、「样式」面板（有地形时还有地形设色）、命令面板。窗口在 `map_app::geography_ui`：精细程度（1/4 度或 1/8 度）、山地多少、最高峰、河流侵蚀、补充河流数、是否算气候；「生成」与「换一种」（换种子）。后台线程生成，每帧 `poll_geography` 收取；`WorkContext` 变了就不采用并提示。结果作为一步撤销「生成地理」；原来没有设色时自动切到分层设色。
- **地形**（`map_core::geogen::generate(doc, &GeoSpec) -> (Document, GeoReport)`）：全球等经纬网格，每格按格心读出海、陆、湖（`environment::face_grid::sample` 改为 crate 内可见，`climate::ocean_faces` 区分海与湖）。两侧到海岸的距离用 8 邻域 Dijkstra，并记下最近的海岸格。抬升：海岸向内缓升，低频噪声的隆起与盆地，两种尺度的丘陵；面向大洋（16 个方位上开阔海面的平均）且被低频图样选中的约三分之一海岸，在内侧约 150 km 起一条山脉；内陆按扭曲的脊状噪声起造山带；小岛中央起峰。地图上的线索：山峰、火山符号（高斯隆起，半径至少 1.3 格），`Deco::Peaks` 线路（沿线山脉），名称或图例含“山/岭/峰/mountain/range/highland”的斜线区域（山地）或“高原/plateau”（平坦的高地）；已画河流附近的抬升减弱。每格再乘 0.75–1.25 的哈希扰动，让水流汇合而不是并排直下。
- **侵蚀与水系**：`erosion::carve` 以强度 1 求水流功率定律的稳态（输入放大 1000 倍，避免 1 m 的下限把低地削平），再按「河流侵蚀」与原抬升面混合、平滑一次，最后沿稳态的汇流网络让每格高于它的下游格（不留洼地和平台，否则填洼会让河流沿网格走直线）。陆地高度用 `0.06·f + 0.94·f^γ` 映射，γ 二分使陆地平均约为最高峰的 0.105（默认 6000 m 时约 620 m；地球约 840 m，含南极与青藏），海拔 1500 m 以上约占一成。湖面取最低湖岸减 1 m。已画的河流沿线逐格取下游最小值刻谷，两岸压低；在内陆中断的河流沿汇流方向延伸到水边，保证河谷能排水。
- **海底**：大陆架约 70–170 km（主动边缘缩到四分之一），陆坡 80 km 降到约 −3000 m，深海平原约 −4600 m；主动边缘外约 160 km 有海沟；两块陆地的最近海岸分界处起宽缓的洋中脊（约 +1700 m，宽约 450 km），离岸 300–900 km 渐入；再加起伏。
- **补充河流**：在最终地面上 `erosion::routing`/`areas` 汇流，按河口的流域面积从大到小，逆流沿最大的支流上溯（面积不小于最大流域的 2%），与已画河流重合超过三成的跳过；Chaikin 两次加 `smooth::natural`，2000 点以内存为曲线；名称按所在国家的命名风格，不与实体、河流重名，也不取末两字相同的（如“安江江”）。
- **气候**：保留原有气候设置（没有时用默认且不显示），在新地面上 `Scenario::new`。
- **设色**（`map_core::relief`，`Style.relief: Relief { mode, opacity, sea }`，`#[serde(default)]`，旧读者忽略，格式号不变）：`ReliefMode::{None, Hypsometric, Natural, Climate}`。分层设色用地形图惯用的 19 级陆地色与 9 级水深色；自然色按每格气候（模型 3.75° 网格的逐月气温、降水双线性插值，气温按 6.5 °C/km 改到该格高度）分柯本类，取各类的地表色（雨林、草原、荒漠、森林、苔原、冰原），2600–4200 m 渐成裸岩；气候类型用柯本标准色。没有气候时自然色和气候类型暂按分层设色并提示。晕渲烘进颜色。陆地图只画本格和 8 邻格都是陆地（按地图画出的水面 `water_mask` 与高度判断）的格，所以设色不溢到海和湖里，沿岸一格露出国家颜色；`theme::evaluate_with` 在设色打开时把国家与陆地颜色按覆盖程度混向低地绿，二者衔接。海洋图在陆地下面、海洋多边形上面。
- **界面显示**：`App::poll_geography` 在后台用 `relief::rasters_of` 生成两张图（键为地图形状表——面、边、点——的指针、地形与气候的指针、设色、晕渲、半径；改名、移城市等不动形状的编辑不重画），完成前继续显示旧图；`relief_frames` 把海洋图放在陆地下、陆地图放在陆地上，开着设色时不再单独画晕渲。地图左下角的图例显示海拔色带或图中占陆地 1% 以上的气候类型（最多 12 类，按面积排序）。
- **导出**：`Scene.under` 新增（水深图，画在海洋多边形之后、海岸晕带与陆地之前）；`Scene.shade` 在设色打开时是陆地设色图。PNG、SVG（`<image id="sea-depths">`）、PDF（`/Under`，与晕渲各带 SMask）都画出；图例换成海拔分级或气候类型。
- **脚本与 AI**：`edit.generate_geography`（`detail`、`seed`、`relief`、`peak_m`、`erosion`、`rivers`、`climate`、`style`，返回 `GeoReport` 与设色）与 `edit.set_relief`（`mode`、`opacity`、`sea`、`hillshade`）；MCP 工具数 53；助手系统提示加了一句。
- **验证**：`map_core::geogen` 四项（陆海符号逐格与地图一致、大陆架浅而洋中深、同种子同结果、平均高度与山地比例在地球范围内；已画河流沿途不升高、湖面水平；山峰符号与山形线路抬高地面；补充河流从高处流到低处、气候算出、自然色得到多种地表；无陆地报错）；`map_core::relief` 两项（色带走向、陆地图不出海岸与湖岸、平坦海底取对应水深色）；`map_io` 的 `a_physical_map_in_every_picture`（水深图、陆地设色、图例、国家颜色混向低地、PNG/SVG/PDF 的图片对象）；`map_api` 的 `a_drawn_map_given_its_geography`；`map_app` 的 `geography_is_made_for_the_map_in_one_step_and_drawn_as_a_physical_map`（后台生成、一步撤销与重做、两张图的上下次序、自然色、关闭设色）。手动：`terrain::pictures_of_a_physical_map` 导出示例世界的三种设色与局部放大图，`interface_film::geography_for_a_drawn_map` 在离屏的真实界面里打开窗口、生成、切换设色并在球面上查看。示例世界在标准网格下约 0.6 秒（含气候），精细网格约 2.1 秒（见上一条“提速”）。
- **限制**：地形是统计意义上像地球，不是板块运动的模拟；山脉位置由噪声与海岸开阔程度决定，作者只能通过山峰、山形线路和“山”名区域来指定；网格最细 1/8 度（约 14 km），放大到城市尺度时设色和晕渲会显出格子；之后再改海岸时地形不会自动更新（设色按地图水面避开新海，但新陆地没有高度），需要再生成一次；补充河流不避开国界，也不会穿过湖泊；自然色的气候来自 3.75° 的模型网格，边界呈大块；分层设色只有一套色带，不能自定义；没有在真实窗口里操作过（只有离屏界面）。

### 2026-12-12 · 速写画笔：一支笔按落点画成陆地、国家、河流、国界、道路与城市

- **入口**：工具 `Tool::Sketch`（快捷键 N，「速写画笔」）。工作室浮动工具条在选择之后、窄窗口也保留它；「绘制」菜单「地形与水系」第一格；空白地图的「开始创作」卡片首选「用速写画笔开始」（原「绘制第一块大陆」仍在菜单里）。经典界面的工具栏同样有它，选项栏列出各种笔画画成什么。
- **读笔画**（`map_core::sketch`，新模块）：`read(doc, &Mark, near)` 给出 `Reading { choices, why }`，`make(doc, &Mark, Intent)` 在副本上画成并返回 `Made { doc, summary, name, km2, entity, line }`。规则是固定可解释的：圈的陆地占比低于 0.2 为海上（`Land`、`Islands`，有国家时 `Coast`）；0.2–0.75 为跨海岸（多半是某国的则先 `Coast`，否则 `Land`，再 `Country`、`Lake`）；其余为陆地上（`lasso::survey` 推荐城镇时先 `Town`；无主占六成以上为 `Country`；一国占 85% 以上为 `Province` 再 `Country`；另有 `Lake`、`Forest`、`Settlements`）。线：两端都在城市附近为 `Road`；一端陆地一端水为 `River`；沿线 24 个等距采样中最多的那国占五分之一以上、且两端都不在它境内为 `Border`；两端都在水上为 `Road`（航线），都在陆地上为 `River`；其余作为备选。点：陆地上为 `City`，水上报错。
- **画成**：陆地、湖泊、扩张用 `smooth::natural`（与 `edit.draw_land` 相同的自然轮廓）；新国家只取圈内的陆地（各国用 `transfer_land`，无主陆地用与面相交后的 `Take`），海不变；新地区用 `Subdivide`；国界按线两侧各做一个延伸多边形，取该国土地较少的一侧 `transfer_land` 给新国家（上级与原国相同）；河流从陆地端开始加自然曲折并存为曲线；道路两端吸到城市并以两城命名；城市写入所在国，国家没有首都时成为首都。名称用 `names::unique`，风格取所在单位的 `name_style_for`，与已有实体和河流不重名；新国家的颜色从调色板中取邻国没用过的；选了年份时新国家、地区从该年开始存续。同一笔画同一结果（种子取自点）。
- **界面**（`map_app::sketch_ui`）：按住拖动记录笔画（屏幕上每 3 px 一点），终点回到起点 28 px（或笔画长度的 6%）以内算闭合，画时笔尖旁提示「松开：画成一圈 / 一条线」并预览填充；短于 6 px 为点。松开后先 `read`，再在后台线程 `make` 最可能的一种，每帧 `poll_sketch` 收取：期间 `WorkContext` 变了就丢弃并提示重画；否则作为一步撤销（标签「速写…」），选中画成的国家、城市或线。笔画旁的卡片写出画成了什么、「看作」的理由、「也可以是」的其他读法（点一下在后台重做：撤去上一种的那一步再压入新的一步，所以仍是一步）以及「撤销这一笔」。地图随后被别的操作改动（含撤销、换年份）时卡片自动收起。所有文字有英文。
- **脚本与 AI**：`edit.sketch`（MCP 工具 `edit_sketch`，工具数 51）：`points`、`closed`、`as`、`near_km`，返回 `made`、`choices`、`why`、`name`、`km2`、`entity`、`line`。助手的系统提示加了一句用法。
- **验证**：`map_core::sketch` 四项测试（海上圈成陆地、陆上圈成国家再圈成地区和湖；跨海岸的国家只取陆地且海面积不变、国家海岸读作扩张；线成河、横穿成国界且较小一侧分出、点成城与首都、两城间成路；同一笔同一结果）；`map_api` 的 `a_world_sketched`（从空白世界一笔笔画出陆地、国家、首都、河流，用 `as` 改成道路，非法读法报错）；`map_app` 的 `strokes_are_made_at_once_and_another_reading_takes_their_step`（后台画成、换读法仍为一步、撤销回到笔画之前、过期结果丢弃、海上点不成城）；手动片段 `interface_film::sketch_by_hand` 在离屏的真实工作室界面里用模拟鼠标画了五笔（陆地、国家、首都、河流、国界）并检查结果与截图。`tools\check.cmd` 通过（语言目录与 Python 校验、Release 构建、513 项 Rust 测试通过、8 项按配置忽略、clippy 在改动处无警告）；这次因本机正开着一个 `target\release\atlas.exe` 窗口，检查在另一个目标目录（`CARGO_TARGET_DIR`）里完整跑了一遍。
- **限制**：读法是固定规则，不看笔画的形状（细长的圈也会当成国家）；圈不能自相交（叠加运算会报错，卡片显示原因）；新国家的边界沿笔画画成平滑曲线，不加自然曲折；横穿国家的线若两端落在别国境内，较小一侧的判断按延伸多边形近似；群岛、城镇、聚落、林地的说明文字来自 `lasso` 报告，只有中文；没有在真实窗口里用真鼠标操作（只在离屏界面里用模拟输入）。

### 2026-12-11 · 0.3.0 Alpha

- **版本**：根 `Cargo.toml` 与 `Cargo.lock` 中的工作区版本改为 0.3.0-alpha（只改了 8 个工作区 crate）；`map_io::project::RELEASES` 加入 `("0.3.0-alpha", 13)`，所以本版的关于窗口不再写"发布版只读到格式 11"，保存格式 12、13 也不再提示"已发布的版本都打不开"。README 的版本说明、下载链接与功能列表随之更新。
- **内容**（0.2.5 之后，详见本节各条）：平滑缩放与标注过渡；各级边界与名称的层次；介绍短片；一万个国家、GB 级保存与受限的 AI 接口；平滑边界与厘米级缩放（格式 12）；城市街区（格式 13）；所圈即生成；河流侵蚀、季节能量平衡与水汽收支气候、柯本分类；世界合理性检查；按工程审查的修复与补齐。
- **发布记录**：源码提交 `4ccb2bf`，附注标签 `v0.3.0-alpha`，GitHub 上为 Alpha 预发布。从该提交的干净克隆运行 `tools\package.ps1`：Release 构建、二进制不含本机路径与用户名的检查、解压自检（首行为"0.3.0-alpha · 4ccb2bfbf（工程格式 1–13）"，世界生成、划分、道路、气候、保存回读、保存点、随附字体、PNG/SVG/PDF 导出全部通过）。Windows x64 ZIP 有 105 个文件，大小 53,219,092 字节，SHA-256 为 `e8d52f9189872c72b89cc785e85e73a9c7fe979ad5c68ddd29d74067d9ab38ed`；`.zip.sha256` 与 0.2.5 的格式相同。上传后 GitHub 记录的摘要与本地一致，重新下载后校验通过。发布前该提交的 CI 通过。
- **打包注意**：干净克隆里没有 `tools\local.cmd`（被 git 忽略，指向本机未在 vswhere 注册的 Visual Studio），打包前要复制过去，否则找不到 `link.exe`。

### 2026-12-11 · 按工程审查补齐：街区导出、撤销预算、版本与格式、后台预览、合理性选项

- **街区进入导出**（`map_io::scene`）：`Scene::town` 是所示年份的城市平面，分两层：地块（含洞）、街道（细线、外框、填充，按实际宽度 = 米 ÷ 该处每像素米数，取南北与东西比例的几何平均）、建筑（按层数加深）；第二层是大于 10 像素的建筑轮廓。PNG、SVG（`<g id="town">`）、PDF 在陆地与晕渲之上、国界与河流等线条之下画它，版式视图经 PNG 渲染也显示。小于 1.2 像素的地块、2 像素的建筑不画；窄于 0.8 像素的街道在每像素 60 m 以内画成细线，再远不画；图幅外的要素略去；街道与环先展开再在地图边缘切开。纸面画板、插图随之生效。测试 `a_town_plan_is_exported_at_its_scale_and_year`（洞、街宽与比例尺的误差 5% 内、年份过滤、世界图上不画、SVG 层次、PNG/PDF 可渲染、日界线在图边截断）。
- **GeoJSON 城市街区**（`geojson::export_urban`，`batch::Format::GeoJsonUrban`）：所示年份的街道（LineString/MultiLineString，`width_m`）、地块（Polygon，带洞）、建筑（Polygon，`levels`），属性 `layer`（street/plot/building）、`id`、`name`、类别（工程文件中的英文键与中文名）、`from`/`until`。导出窗口在有城市平面时显示，世界资料的逐图导出列表加在末尾（选择按序号保存）。没有对应的 Shapefile（几何类型混合）。测试 `a_town_plan_exports_as_its_own_layer`。
- **撤销预算计入城市平面**（`change.rs`）：`ChangeSet::urban`；旧状态独占的街道点、地块环与洞、建筑环和名称计入 `old_bytes`，两状态共享的子树由差分跳过。树路径复制的估算以旧树本身为上限（原先整图替换时会按路径数高估约 3 倍，对拓扑同样适用）。测试：1 万栋建筑整图删除计入不少于全部轮廓；移动一栋只计约一栋；反复整图替换时历史按预算淘汰。
- **程序版本与工程格式**（`map_io::project`）：`RELEASES` 记各发布版能读的最高格式（0.2.1 为 8，0.2.2 为 9，0.2.3–0.2.5 为 11）；`required_format`、`oldest_release_reading`、`format_brings`、`build_description`。新增 `map_io/build.rs` 记录构建所用提交（`ATLAS_BUILD_COMMIT`，无 git 时不记）。关于窗口显示提交、可读写的格式 1–13，以及"同名发布版只读到 11"；保存的格式没有发布版能打开时，状态栏写明格式号与原因；自检首行与崩溃报告带上构建信息。程序版本号本身未改（发布时再定）。
- **预览在后台生成**：圈选生成（`lasso_ui`）与城市工具的圈选街区（`urban_ui::preview_town`）在线程中生成，每帧 `poll_lasso`/`poll_town` 收取。圈选一次只跑一个任务，期间改的设置在其结束后只按最新的再跑；回来的结果与当前请求（工作上下文与设置）不符就丢弃。应用直接采用预览出的地图（不再重算），设置已变或仍在生成时拒绝应用；街区按预览时的"替换"设置应用。版式视图的缓存键改为工作上下文。测试 `a_fill_made_in_the_background_is_applied_as_shown_and_only_for_its_map`（在独立进程中起无窗口的 App：生成中改种子不应用旧结果、换年份后重新生成再应用、应用的地图与预览完全相同；街区在生成期间换年份会重新生成，建筑起始年份为新年份）。
- **合理性检查**：`check_with(doc, &Options { population, gdp, skip })` 可指定人口、经济字段与跳过的规则，`RULES` 列出全部 17 条。人口留空为未知（计入 `unfilled`），填 0 为无人（`zeros`）：国家填 0 而城市有人为矛盾，城市填 0 为提示，过半留空时提示一次。新增 topic `records`：首都在所示年份不存在（`capital_not_in_year`，原先会误报为"没有首都"）、外交关系有效而一方不存在（`agreement_party_absent`）。窗口可选字段、按规则停用、逐条"忽略"（本次运行有效，不写入工程）。`checks.run` 接受 `plausibility: {population, gdp, skip}`，返回所读字段、留空与填 0 的个数；未知字段或规则名返回错误。
- **验证**：`tools\check.cmd` 通过（语言目录与 Python 校验、Release 构建、507 项 Rust 测试通过、7 项按配置忽略、clippy 无新增警告）；没有在真实窗口中操作新界面（关于窗口、导出选项、合理性窗口的控件、预览的转圈提示），导出图只由测试检查形状与顺序，没有人工看图。
- **仍未做**：降级导出（另存为旧格式并列出省去的内容）；导出图例中的街区类别与街名；圈选生成的计算不能中途取消（过期结果只是丢弃）；合理性的忽略不随工程保存、阈值不随年代变化；审查中其余功能补齐与优化项。

### 2026-12-11 · 按工程审查修复：城市要素的年份、陆块携带街区、侵蚀世界的划分、过期预览

- **按年移除城市要素**（`UrbanPlan::retire`，`clear_inside` 加 `year`）：选了年份时，之前已有的要素改为前一年结束，从这一年或以后才有的要素删去，在此之前已结束的不动；不选年份时照旧删除。界面删除、区域移除、生成替换（界面、`edit.fill_town`、`edit.remove_urban`、圈选城镇）都走这条路。测试：核心 `taking_away_from_a_year_leaves_the_years_before`；接口 `removing_city_items_in_a_year_keeps_the_years_before`（1700 年的建筑在 1800 年移除或被新街区替换后，1750 年仍在，存盘回读一致）。
- **移动陆块携带街区**（`land_move.rs`）：完全在所选陆块上的街道、地块（含洞）与建筑随之变换，宽度不变；伸到未选陆块上的要素使整个移动被拒绝，并写出类别、名称与位置。测试 `a_town_plan_on_the_block_moves_whole_and_one_reaching_off_it_stops_the_move`。
- **侵蚀世界的划分写回**：原因是单位轮廓沿海岸线与已有边重合，一个落在海岸线段中间的交点使布尔运算留下同侧重叠。`Plan.draw` 现保存未按国界裁切的网格区域，按 `Subdivide`（只改本国直属的土地）画出，线条与海岸、国界交叉而非重合；某个单位失败时退回原来的裁切轮廓。极区国家仍用裁切轮廓。`partition` 测试恢复默认侵蚀，湖泊与飞地用例对侵蚀与不侵蚀两个世界都跑，并检查各单位面积之和等于原国土、海域不变。三个世界 216 次划分的压力测试前后都没有失败（改动后 1400 个单位全部走新路径），这项测试本身不能显示改进。
- **过期预览与报告**（`app::WorkContext`：编辑代数、画板、年份、分区层）：圈选生成与城镇生成的预览在任一项改变后不再显示；应用时若已改变，则按现状重新预览并要求再次确认；应用失败时保留范围与参数。合理性窗口按此加气候结果重新检查；检查固定在政治层（文化、宗教层的单位不是国家）。测试 `an_edit_or_another_board_year_or_layer_makes_a_preview_stale`。
- **验证**：上述测试与 `map_core`、`map_api` 相关测试通过；**没有跑完整检查**，没有在真实窗口里操作。
- **审查中尚未处理**：城市平面计入撤销内存预算、街区进入 PNG/SVG/PDF 导出、程序版本与工程格式读取能力的标注，以及功能补齐清单与优化各项。

### 2026-12-11 · 世界的合理性检查

- **检查**（`map_core::plausibility::check`，新模块）：在所选年份、当前图层上按固定规则检查世界，每条结果有轻重（`Conflict` 矛盾、`Doubt` 存疑、`Note` 提示）、主题（位置、人口、经济、气候）、规则名、所指的国家或城市，以及写明地球上常见范围的说明，从重到轻排列。人口读字段 `population`、`pop` 或 `人口`，经济总量读 `gdp`。
  - 位置：城市在水面上；城市的上级国家与所在土地不符；首都不在本国；有城市却没有首都。
  - 人口：人口或经济总量为负；城市人口之和超过全国；九成以上住在已记录的城市（面积 1000 km² 以下的城邦除外）；面积超过 5000 km² 而每 km² 超过 1500 人（地球上最稠密的大国约 1300）；有人口的城市不少于 6 座时，位序—规模指数（ln 人口对 ln 位次的最小二乘斜率）不在 0.6–1.6（各国实测多在 0.7–1.5）。
  - 经济：至少 4 国有人口与经济总量时，人均值偏离中位数 40 倍以上；只比较倍数，与单位无关。
  - 气候（有气候结果时）：柯本 E 类中超过 10 万人的城市；BW 类中超过百万人的城市；过半国土（按气候网格）为 E 类却每 km² 超过 20 人。
- **入口**：「工具 → 合理性检查…」打开窗口（`plausibility_ui.rs`），地图或年份改变时重新检查；单击一条选中并放大到相应的国家或城市。接口不新增操作：`checks.run` 增加 `plausibility`（`summary`、计数、`findings`），MCP 工具仍为 50 个。
- **评估**：[强化学习评估](RL_EVALUATION.md) 新增第七节，逐项评估地形、气候、圈选生成与合理性判断是否需要学习方法。结论是都先不用：前两项是求方程，后两项是按规则打分，都不是逐步决策；合理性判断缺少“合理”的标注，下一步应改用真实国家数据的分位数代替固定阈值。
- **验证**：
  - `plausibility` 五项单元测试：精确的 Zipf 序列指数为 1；生成世界配上合理人口与经济总量时没有矛盾，也没有密度和人均值的提示；水上城市、负人口、过密国家、人均值离群都能查出，且矛盾排在最前；城市人口超过全国能查出；北纬 72°–80° 加一块陆地放百万人城市，算出气候前不报，算出后该处为 E 类并报 `polar_city`。
  - `map_api` 的 `answers_agree_with_each_other`：测试世界上 `checks.run` 的国家数与 `entities.list` 一致，有人口数据；结果为 4 条“没有指定首都”的提示。
  - 完整检查通过（496 项测试，7 项按配置忽略；clippy 对新代码无提示）。
  - 没有在真实窗口里打开过检查窗口。
- **限制**：
  - 结果的说明文字只有中文（窗口的标题、轻重与主题有英文）。
  - 阈值是固定的经验值，不随年代变化（古代世界的城市化与密度本应更低）。
  - 城市归属按所在地块的当前图层判断；城市的人口与国家人口不要求同一年份。
  - 没有检查河流、道路与地形是否相称，也没有检查历史事件的先后。

### 2026-12-10 · 地形侵蚀、季节能量平衡与水汽收支、柯本分类

- **河流侵蚀地形**（`map_core::erosion`，新模块）：流水侵蚀定律在抬升与侵蚀平衡时的解（Braun & Willett 2013；Cordonnier 等 2016）。优先洪泛（Barnes 2014，填洼时加 1e-3 m 的坡）后按最陡下降连成汇流树，从河口向上按 z = z_下游 + U·Δx / A^m（m = 0.45）逐格求高；抬升 U 取噪声地形的相对高度（下限 0.02），汇水面积每轮重算，共 10 轮。结果按最高 0.1% 陆地保持原有山峰的比例缩放，再与噪声地形按 `strength` 混合。`Report` 给出 Hack 指数（主河长 ∝ A^h）、河道凹度、前后的平均与中位高程和用时。
  - 向导（`worldgen`）：`WorldSpec.erosion`（默认 0.75）在定海平面后、分国家前侵蚀；国家扩张速度的随机幅度由 0.3 调到 0.42，使国家大小的差异与侵蚀前相当（侵蚀使地形更平缓，速度差变小）。界面为向导的「河流侵蚀」滑块；`edit.generate_world` 与 MCP 的生成工具加 `erosion` 参数。
- **柯本–盖格分类**（`climate::koppen`，新模块）：按 Peel 等（2007）的规则（先 E，再 B，再 A，再 C/D）分 30 类，颜色取 Beck 等（2018）。气候图新增「柯本气候分类」层（`Field::Koppen`，分类量，与气候类型一样保留类别边界），数据面板显示代码与中文名。
- **气候模型**（`climate/model.rs`，重写温度与降水两部分，接口不变）：
  - 温度：每格每月先求辐射平衡温度（日照、反照率、温室参数、冰雪反馈），再解季节能量平衡 C ∂T/∂t = B(T_eq − T) + D∇²T（North、Mengel & Short 1983）：陆地热容为 50 m 海洋混合层的六十分之一，湖泊为三成，热量沿球面扩散（极区按纬度圈过滤）。周期解按季节谐波（前 5 个）逐个用复对称共轭梯度（COCG，对角预条件）求出；温度在海平面求解，再按直减率降到地面高度。大陆内部的冬冷夏热、季节提前与海洋的滞后由此而来（旧模型逐格独立，海陆之间没有热交换）。温室常数由 32.8 调为 37.3，补上模型未含的云与洋流的效果。
  - 降水：逐月解空气中的水汽收支，按纬度行南北往返扫掠（行内同时更新，经向处处相同的世界结果严格相同），到变化小于 0.02 mm 为止。水面蒸发每升温一度约多 6%；水汽随风平流、随涡旋扩散，在上升处降落：追随太阳一半赤纬的热带雨带（宽约 0.23 个 Hadley 环流圈）、两侧的风暴带、迎风坡。下沉的副热带降水效率只有雨带的 0.013 倍，落到陆地的雨 17% 就地再蒸发。风场在原有三圈环流上加了海陆冷暖差引起的风（每度 1.05 m/s）。没有水面的世界不再下雨。
  - 未从文献直接取得的常数在粗略地球上拟合，包括热扩散、全球混合、蒸发、降水效率、雨带宽度与位置、涡旋扩散、再蒸发和热成风。先对温度做网格搜索，再对降水的 11 个参数做随机搜索，并在较优者附近细化。拟合目标为纬圈均温、九个地点的冬夏温度与年降水、全球均值，以及陆地各柯本大类的面积占比。
- **地球对照**（`map_core/tests/climate_earth.rs`，新测试）：各大陆用几十个点画出，扣除哈德逊湾，南纬 68° 以南为南极冰盖；青藏、落基、安第斯、东非等高原按块赋高，用「标准地球」设置运行。
  - 结果：全球均温 14.2 °C，年降水 1130 mm；赤道带 28.0 °C，60°N −1.8 °C。
  - 陆地（不含南极）柯本大类：A 20%、B 25%、C 15%、D 26%、E 14%。常见统计约为 19%、30%、13%、25%、13%，出自 Peel 等 2007；本次只确认了论文本身，没有核对各大类的数字。
  - 断言：全球均温 12–17 °C，降水 750–1400 mm，赤道 24–30 °C，各大类与统计相差小于 8 个百分点；婆罗洲为 A，撒哈拉与澳洲内陆为 B，西伯利亚为 D。
  - 一次计算约 0.09 s（发布构建）。
- **改动的已有测试**：
  - `map_io/tests/climate.rs` 的雨影测试原用全陆地的世界。新模型下那里没有水汽，两侧都不下雨，所以改为陆地东侧（信风上风向）是海。
  - `map_core/tests/partition.rs` 的测试世界固定为 `erosion: 0.0`。侵蚀后同一种子的世界里，`a_lake_and_an_enclave_inside_stay` 的四个方案之一写回时报“两个多边形从同一侧使用了同一段边界”。这是带洞单位写回的已有缺陷，被新地形触发，没有修，已列入 §11。
- **验证**：
  - `erosion` 三项单元测试：汇入海洋；凹度与 Hack 指数在地球范围内；strength 为 0 时不变。结果 θ 0.90、Hack 0.594，中位高程 794 → 354 m。
  - `worldgen` 新增 `rivers_carve_the_land_as_on_earth`。同一世界侵蚀前平均/中位高程 1128/654 m、Hack 0.455、凹度 0.146；侵蚀后 638/319 m、0.578、0.265。国家大小变异系数 0.53，每个世界约 430 ms，其中侵蚀约 175 ms。
  - `koppen` 两项：13 个实测站点分类正确（新加坡 Af、加尔各答 Aw、开罗 BWh、罗马 Csa、伦敦 Cfb、香港 Cwa、莫斯科 Dfb、北京 Dwa、雅库茨克 Dfd、悉尼 Cfa、珀斯 Csa、巴罗 ET、东方站 EF）；代码、名称、颜色一一对应。
  - 地球对照如上；`map_io` 的 10 项气候测试全部通过，含参数搜索、外星预设与雨影。
  - 完整检查通过（491 项测试，7 项按配置忽略；clippy 对新代码无提示）。
  - 没有在真实窗口里看过新的气候图与向导滑块。
- **限制**：
  - 地球对照的已知偏差：印度季风到不了内陆，印度中部算成沙漠；大陆东岸夏季偏干，美国东部算成地中海气候；西欧冬季偏冷，因为热量靠扩散，没有被风从海上带来；亚马孙与刚果算成热带草原而不是雨林。
  - 气候界面里的图层名和柯本类名没有经过翻译，其他气候图层名原本也是如此。
  - 气候目标的参数搜索每次评价约 0.09 s，比旧模型慢，搜索相应变长（在后台线程）。
  - 侵蚀没有沉积，也不改变海岸线。

### 2026-12-09 · 所圈即生成：识别圈出的范围并填充

- **识别**（`map_core::lasso::survey`）：在范围的外接框上取约 1600 个采样格（按纬度余弦加权），得出面积（球面）、陆地比例、各归属占陆地的比例、范围内存续的城市、穿过的河流、城市平面要素数，地图有地形时的平均与最高高度。推荐：陆地七成以上时，60 km² 以内为城镇，更大为聚落与道路；陆地三成以下为岛屿；其余（海岸）按陆地部分的大小推荐城镇或聚落，其次岛屿。
- **生成**（`lasso::generate`，返回新文档与 `Report`，确定性随种子）：
  - 城镇：范围与陆地面求交（陆地背景时减去水面），每块陆地各跑一次 `urban::fill`，陆上湖泊里的建筑与地块去掉、街道裁剪；居民写入范围内唯一城市的 `population`（`record_population`：没有字段时新建，已有值不覆盖并返回原值），没有城市时在最大一块陆地的内点新建一座，名称按归属国的名称风格。
  - 岛屿：在采样格上做距离变换（两遍倒角，1 与 √2），取离陆地、范围边缘和已放岛屿最远的格子放岛；主岛占可用空间的 65%，其余 30–55%；轮廓为 `sample::blob` 加 `smooth::natural` 的分形海岸，以 `apply_smooth` 加为陆地，彼此留出海峡。最多 7 座。主岛超过 300 km² 时设港口：岛上人口按最好土地密度的一半，港口为这片土地按间距可容纳的城镇中最大的一座（位序—规模）。
  - 聚落与道路：采样格（约 6000 个，向外多取 30 km 以看到范围外的海岸）上的地面条件 = 1 + 1.2·e^(−海岸距离/15 km) + 1.2·e^(−河流距离/8 km)，有地形时 300 m 以上逐渐降低，纬度 50° 以上降低。总人口 = 陆地面积 × 密度 × 平均条件 / 最大条件。城镇按条件、少量随机和离范围边缘的远近排序依次放置，彼此不近于 0.75 个间距（中心地间距的做法，Christaller 1933），数目为陆地面积 / 间距²，最多 80 座（超出时间距放宽并在说明中写出）。城镇人口（默认 15%）按位序—规模分配（第 k 大为最大的 1/k，Zipf），已在范围内的城市一起排位且不覆盖已有人口；名称按归属国风格；最后用 `road_plan` / `apply_roads` 连接。
  - 湖泊：陆地上离水与边缘最远处挖出 0.6 倍可用半径的湖。林地或山地：最大一块陆地标为斜线区域（树木或山峰图案），名称用新增的 `names::feature`（"…林"、"… Forest"）或山脉名。
  - `Report` 给出新增陆地与水域面积、岛数、各城市（新建与否、是否写入、原有记录）、道路条数与长度、城镇数字、总人口、所用假设，`Report::summary` 为一行摘要。
- **界面**：新工具「所圈即生成」（O，`lasso_ui.rs`），像斜线区域一样画出范围（可吸附并沿边界描线）。工具面板列出识别结果和五种生成方式（标出推荐与适合），可改种子、人口密度、城镇人口比例、城镇间距、是否修路和城镇的生成设置，改动后立即重做预览。预览画在地图上：新海岸与湖岸、道路、城市点与人口（名称按人口从大到小放，避开已放的名称）、斜线区域的轮廓、城镇的街区。「应用」时在 `App::edit` 中按同样设置重新生成，整个结果为一步撤销；预览期间地图被改动时自动重新识别。
- **接口**：只读 `area.survey`，编辑 `edit.fill_area`（`kind`、`seed`、`density`、`urban_share`、`spacing_km`、`roads`，以及城镇参数），MCP 工具 50 个。`map_api::urban::record_people` 改用核心的 `record_population`。
- **验证**：
  - `map_core::lasso` 四项测试：识别（小范围陆地为城镇、大范围为聚落、海上为岛屿、跨海岸约一半陆地）；聚落（数目、每座城镇有路、第二大为第一大的一半、人口字段与报告一致、间距、海岸附近 0.3° 的条带（约占陆地 15%）里至少有四分之一的城镇、同一种子结果相同）；岛屿面积与范围外不变、湖泊面积与周围陆地保留；跨海岸的城镇建筑都在陆上并新建城市、人口与居民数一致。
  - `map_api` 的 `a_circled_area_is_recognised_and_filled_with_its_figures`；`every_advertised_operation_answers` 覆盖 `area.survey`。
  - 离屏：新增 `interface_film::lasso_by_hand`（`#[ignore]`）用指针圈出范围：跨海岸的聚落（80 座、139 条道路，约 220 万人，预览 105 ms）、海上岛屿（7 座，应用后 Ctrl+Z 一步还原面数）、放大后跨海岸的城镇（2002 栋建筑都在陆上）。看过各步取图，据此改了名称重叠、港口人口过大与城镇贴着范围边缘排成一列的问题。
  - 完整检查通过（484 项测试，7 项按配置忽略）。
  - 没有在真实窗口里手动操作。
- **限制**：
  - 预览与应用在界面线程上同步计算（测试世界里 5–110 ms），大世界或大范围时会卡顿。
  - 地面条件只看海岸、河流、高度与纬度，不看气候、土壤与已有道路；人口密度、城镇比例与间距是给定的假设，结果在面板与接口的说明里写出。
  - 岛屿与湖泊没有名称（水面和无主陆地没有命名的位置）；新城市不归属任何国家，除非落在已有国土上。
  - 聚落的道路只连新旧城镇，不考虑范围外的城市。
  - 跨日界线与靠近极点的范围没有测试。

### 2026-12-09 · 城市街区：米级的街道、建筑与圈选生成

- **数据**：`map_core::urban`。`Document::urban`（`Option<Arc<UrbanPlan>>`）含街道（中心线、宽度以米计、等级）、地块（街区、公园、广场、水面、农田、墓地、庭院、城区，可带洞）、建筑（轮廓、层数、用途），各带年份范围，三类共用一个编号计数器。几何在局部平面（`Plane`，以米计，往返精确）中计算。工程格式 13，只有含城市平面的工程才写 13；读取时校验坐标、宽度与编号。
- **生成**（`urban::fill`）：
  - 网格方向取范围内已有街道的主方向（边方向按四倍角加权平均），没有时取范围的最小外接矩形长边；中间的线为大道，可加弯曲（三个随机相位的正弦叠加）。
  - 街道按宽度缓冲后合并（`geo` 的 `Buffer`、`BooleanOps`），从范围中减去得到街区；离中心最近的街区为广场，按比例留公园。
  - 地块按 Vanegas 等（2012）的最小外接矩形划分：进深超过两块地的街区先沿长边分成背靠背的两排，此后每块沿临街边横切，两半都保留临街边；凸多边形用半平面裁剪，其余用布尔运算。不临街的地块成为庭院。
  - 建筑为地块向内退让（凸多边形逐边平移裁剪，其余用负缓冲），层数从中心向外递减，大道旁多为商铺，外围有少量工坊。
  - 数字（`UrbanStats`）：建筑面积按每人 30 m²、每个岗位 25 m² 换算；商铺底层算岗位、上层算住户。这是规划常用的经验值，古代城市要密得多。
  - 每次生成同时放一块「城区」地块作为远看时的范围。上限：一次 20 万个要素，在世界的主画板上 4 万（`MAIN_MAP_FILL_ITEMS`）。3 km × 3 km、约 1.25 万栋建筑的网格 28 ms，街道弯曲时 0.43 s（本机 release）。
- **界面**：新工具「城市街区」（U，`urban_ui.rs`），五种方式：街道、建筑、地块、圈选生成（预览后在选项栏应用或放弃）、选择。画点吸附到已有街道的转角与中心线，接近直角（7° 以内）时取直角，边长取整到 1 m（每像素 0.1 m 以内取 0.1 m），光标旁显示长度与方位；Ctrl 关闭，Shift 为 15° 步进。建筑可整理成直角（`square_up`：按主方向把各边归为平行或垂直，相邻同向的边合并）或三点画矩形。
- **街区画板**：城市属性中的「新建街区画板」（`urban::street_board`）把城市周围 3 km 的陆地（含湖泊）、河流与城市平面复制到一张新的地理画板，用墨卡托投影，关联在城市之下，然后打开它并切到城市工具。
- **绘制与性能**：城市平面画在地图之上、其他要素之下（`App::draw_urban`）。每个要素在局部平面中三角化一次，按 `imbl` 的差异只更新改过的要素，放进 0.005° 的格子；每帧只看视野内的格子。远近：城区与地块在一像素以上、每像素 250 m 以内出现，建筑在两像素以上，街道按米宽画出（不足一像素时较宽的街道画成细线，60 m/px 以内）。屏幕坐标逐点由 f64 经纬度换算，所以米级下没有抖动。
- **曲线与直线**：`auto_curves`（默认开，选项栏「米级以上画成曲线」）。每像素 10 m 以外画的陆地、湖泊、切分线与重画的国界按所点的点存为平滑边（`inherit_smooth`、`apply_smooth`），斜线区域、河流与线路转成曲线；画的时候预览曲线。放大到米级后仍按直线保存。
- **接口**：`edit.add_street`、`edit.add_building`、`edit.add_plot`、`edit.fill_town`、`edit.remove_urban` 与只读的 `urban.stats`（见 [API](API.md)），MCP 工具 48 个。`edit.fill_town` 在范围内只有一个城市时把居民数写入它的 `population` 字段（没有该字段时新建）；已有记录时不覆盖，只返回两者之比。
- **验证**：
  - `map_core::urban` 七项测试（局部平面精确、手画轮廓整理成直角、地块覆盖街区且九成以上临街、城镇填满范围且建筑不压街道、网格沿已有大道、过大范围被拒绝与校验、街区画板的陆地湖泊与要素）；`map_api` 的 `a_town_is_laid_out_in_an_outline_with_its_residents`。
  - 离屏取图：脚本生成两片城镇（规整与弯曲）后在 250、107、30、10、1 与 0.27 m/px 下查看。新增 `interface_film::city_tool_by_hand`（`#[ignore]`）用指针事件驱动：从城市新建街区画板，画三点街道（边长为整米、两边成直角）、三点矩形建筑（30 × 22 m）、圈选生成并应用、单击选中后删除。
  - 完整检查通过（479 项测试，6 项按配置忽略），新代码没有 clippy 警告。
  - 没有在真实窗口里手动操作。
- **限制**：
  - 城市平面不进 PNG、SVG、PDF 导出，也不进 GeoJSON 与 Shapefile。
  - 没有街名标注；街道之间不连成路网（交叉口不建节点），已有街道只决定方向和挖去街区，不会被延长或打断。
  - 生成的网格只按范围裁剪，不避开水面与地形；街区画板不复制国家归属与线路。
  - 拾取与吸附逐个扫描要素，几十万个要素时会慢。
  - 选择方式下只能修改属性和删除，不能拖动顶点。

### 2026-12-04 · 平滑边界与米级缩放

- **平滑边界**：
  - 边增加 `smooth` 标记（`topo::Edge::smooth`，为假时不写入文件）。带标记的边只存折线控制点，显示时画成向心 Catmull–Rom 样条（Yuksel 等，2011），按弦高容差自适应细分（`map_core::smooth::spline`）。共享几何的容差为 5e-5°（约 5 m，`tess::SMOOTH_TOL_DEG`），近景为四分之一像素，所以折线只有放大到米级才看得出来。
  - 新世界向导生成的边界全部标为平滑，河流转成曲线（`Document::curves`）。
  - 叠加运算之后按点的来源继承标记（`Topology::inherit_smooth`，点按 1e-6° 取键，查 3 × 3 邻格，六成以上的点来自平滑边才算）：被切开的平滑边两段都平滑，新画的直线仍是直线。`overlay::apply_smooth` 可以让新画的线也平滑。
  - 脚本与 AI：`edit.draw_land`、`edit.draw_lake`、`edit.add_river` 增加 `outline`（`natural` 默认、`smooth`、`straight`，见 [API](API.md)）。`natural` 用确定性的中点位移给折线加自然曲折（`smooth::natural`，保留总长 1/40 以上的形状，细节到总长的 1/500，种子取自输入的点），然后存为平滑边或曲线。助手的系统提示同步说明。
  - 工程格式 12：只有含平滑边的工程才写 12（`content_version`）。
- **米级缩放（近景）**：
  - 平面图最大缩放 `camera::MAX_ZOOM = 2e8` px/rad（约 3 cm/px），球体最低高度 `MIN_HEIGHT = 1e-7` 个半径（约 0.6 m），近裁剪面随高度缩小。比例尺在 1 m 以下显示厘米。
  - 每像素小于 10 m（`close_view::CLOSE_M_PER_PX`）时，视图周围三个视口宽的窗口在 CPU 上以 f64 重建（`map_render::local::build`），代替共享几何。坐标相对窗口中心：平面图用投影坐标，球体用切平面（球心投影）坐标，着色器的模式 2、3 再把它们还原到球面上，从而避开 f32 在地球尺度上约 1 m 的量化误差。
  - 面先做 Sutherland–Hodgman 预裁剪，再用 `geo` 的布尔运算与窗口求交，最后 earcut 三角化；线用 Liang–Barsky 裁剪；河流曲线只在窗口附近细分（`Curve::flatten_near`）。选中、悬停、图层与局部视图的叠加线也在同一坐标中重建。
  - 视图离开窗口、缩放变化超过两倍或几何版本变化时重建。在向导世界上重建一次 0.3–0.6 ms。
- **验证**：
  - 新增测试：`map_core::smooth` 四项（样条过控制点并满足容差、只细分窗口内、自然轮廓保形、闭合处无折角）；`map_core/tests/smooth.rs` 两项（向导世界的边界与河流、切割后的继承与 `apply_smooth`）；`map_io/tests/smooth.rs`（保存往返与格式号）；`map_render::local` 两项（局部坐标双向精确到厘米、按窗口裁剪）；`map_api` 的 `outlines_are_natural_unless_asked_straight`。
  - 离屏取图（`interface_film::interface_film`，新增 `ATLAS_FILM_WIZARD`；`ATLAS_CLOSE_OFF` 关闭近景作对照）：平面图每步平移 0.167 m，开近景时画面每步平稳移动 0.76 px，关闭时跳动 0–2 px 并整体偏约 1 m。球体从 3000 km 拉近到 3 m，海岸与边界连续。
  - 完整检查通过（471 项测试，5 项按配置忽略）。没有在真实窗口里手动操作。
- **限制**：
  - 底图（晕渲、参考图）仍逐片元用 f32 反投影，米级下约 1 m 误差，只对分辨率极高的图像有影响。
  - 界面里手绘的笔画仍存为折线，没有标为平滑。
  - 平滑边显示的曲线与存储的折线略有出入，拾取与吸附按折线进行；编辑时还不会把曲线落实为折线。
  - 面网格缓存按面的 `rev` 区分，只改平滑标记不会重新三角化（目前没有只改标记的编辑）。
  - 近景不画海岸晕带和经纬网。

### 2026-12-03 · 三分钟介绍短片：真实地理数据与历史战役

- **镜头**：`interface_film::interface_tour`（`#[ignore]`，需要显卡与 ffmpeg）扩充为 14 个镜头、四段，镜头表在 `tools/tour_video.py` 的 `SECTIONS`、`SHOTS`：
  - 从零创作：新世界向导；手绘新岛并用领土画笔划入邻国；手动切分建国、按面积自动分省；画河、放城市；逐年历史。
  - 大型工程：各级缩放、飞往国家、人口专题图、平面与球体。
  - 真实地理数据：导入的地球（国界、河流、首都），四种投影，人口专题图。
  - 1812 年俄国战役：进军莫斯科（箭头宽度按兵力）、博罗季诺会战（河流、道路、工事、阵线、三路进攻）、冬季撤退；最后是星图。
  - 新增可选环境变量 `ATLAS_TOUR_EARTH`、`ATLAS_TOUR_CAMPAIGN`，不设时跳过对应镜头。每个镜头旁写一份同名 JSON，记录字幕与出现时刻。
- **合成**：`tools/tour_video.py <文件夹> <输出.mp4>` 增加段落卡片、镜头标题框和按时刻出现的字幕；成片 178.7 s（1920 × 1080，30 帧）。需要 Python 3、numpy、Pillow、ffmpeg 与 Windows 自带的微软雅黑。
- **演示数据**：两份演示工程由一个本地示例经程序自己的 GeoJSON 导入（修复模式）生成，示例、数据与工程都不进仓库。
  - 地球用 Natural Earth 1:50m（公有领域）。
  - 欧洲用 historical-basemaps 的 1815 年国界（GPL-3.0），只在本地使用。以 1815 年国界代替 1812 年，与当时的实际国界有出入。
  - 行军路线、兵力与战斗位置按公开史料取近似值。
- **修复**：符号的名称从不显示（`map_detail::draw_feature_names`）。名称紧贴自己符号的框，两框只是相接也算相交；现在两侧各缩进 1.5 px 再判断。
- **验证**：在本地工程上取景、合成一遍，逐镜头抽帧检查；配乐只核对了音量，没有试听。
- **限制**：
  - 在 ±180° 被切开的多边形两侧坐标重合，共享拓扑把两侧当成同一条线。演示中先把这些点移开 0.001°，导入器本身没有处理。
  - 字幕只有中文；镜头依赖所用工程的内容（国家代码、`population` 字段、战役的路线与符号）。

### 2026-12-03 · 万国世界、超大工程的退出与面积缓存

数字见 [性能基准](BENCHMARKS.md) 的同名一节。

- **一万个国家**（`map_bench history 120 84 0`）：
  - 国名路径：`Document::label_paths` 一次扫描归属得出各国地块，再分线程计算；打开、切换年份、导出时的全量计算 9.7 s → 49 ms。
  - 每帧国名：`label_ui::largest_fit_px` 用名称线两侧空间给出的字号上界乘以当地投影比例，先排除画不下的名称，再排版。缩放时每帧界面 CPU 中位数 47.9 → 13.6 ms，P95 59.3 → 25.3 ms。被排除的约 380 万次逐一按完整方法复算过，没有一次本应画出。
  - 侧栏国家列表：国家多时加筛选框，只排版看得见的行（`panels.rs`），0.94 ms。
  - 结论：不是硬限制。剩余约 10 ms 是每帧对一万个国名排序、取淡入状态，可用按视口的空间索引、跨帧保持次序继续压低。
- **面积缓存**：`topo::area_cache()` 原是全进程一张带锁的表，按几何版本存面积，到 200 万条时整体清空，旧文档的条目一直留到那时。现在面积随面保存（`topo::AreaMemo`，无锁，随面释放，不保存进文件）。这是可改善的实现问题，不是硬限制。
- **超大工程的保存与退出**（`map_bench exit <细化 km> <倍数> [工程.atlas]`，分项测编码、写盘、备份、读取与释放内存）：
  - 备份：`map_io::project::save_snapshot` 先写好并同步新文件，再在替换之前轮换备份（`recovery::write_atomic_then`）。`.bak1` 用硬链接指向旧文件，不支持硬链接时退回复制。1 GB 工程的这一步 338 ms → 0.6 ms（热缓存；冷盘上复制更慢）。写入失败时备份不轮换。
  - 关闭：`autosave` 在关闭开始时置 `closing`，正在进行的自动保存不再写恢复快照。
  - 硬限制（当前格式下）：1 GB 工程编码约 4.6 s（单线程 MessagePack + LZ4 块压缩），写盘约 0.84 s。并行分块压缩需要改工程格式。LZ4 块的长度是 32 位，工程正文超过 4 GiB 无法保存。
  - 释放内存约 0.8 s，发生在窗口隐藏之后。
- **验证**：`map_io` 的 `saving_keeps_backups` 增加两项检查：写 `.bak1` 不影响工程本身；写入失败时不轮换备份。基准在 5.5 MB、265.7 MB、1018.5 MB 三个工程上各跑一次。没有在真实窗口里关闭过 1 GB 工程。

### 2026-12-03 · AI 接口：地理查询、高层编辑与安全限制

- **入口**：`map_api::semantic`（新）、`map_api::guard`（新），经 `Session::handle` 与 MCP 暴露；MCP 工具 42 个。说明见 [API](API.md) 的“高级编辑”“安全与限制”两节；AI 助手的系统提示同步列出新工具。
- **地理查询**：
  - `entity.neighbours`：同级邻居、共同边界长度与所占周长份额、海岸与无主边界长度。
  - `entity.outline`：化简轮廓（`max_points` 默认 160、上限 2000）和一个必在其内的点。
  - `world.adjacency`：顶层单位两两的共同边界。
- **高层编辑**：整国并入 `annex`、部分独立 `secede`（按下级单位，或按经纬度、范围、多边形划出土地）、设首都 `set_capital`、符号 `add_symbol`、战役 `campaign`（宽箭头宽度按兵力，战斗符号与时间轴事件）、线路样式（齿、虚线、翻转）、自动配色 `auto_colour`、主题 `set_theme`、空白世界生成 `generate_world`、删除 `delete`（有子单位或引用时需 `force`）。都只改草稿、从请求的年份起生效，拓扑不成立时拒绝。
- **安全**（`guard`）：
  - 写文件：`Outputs::{Anywhere, Within, Nowhere}`。`atlas-mcp` 默认限制在打开工程所在的文件夹，可用 `--out-dir` 指定。限制在文件夹内时：不许 `..`，不许写到文件夹外，不许覆盖不是本会话写的文件。
  - 任何情况下都不覆盖打开的世界，不写设备名与 NTFS 备用数据流。
  - 坐标必须有限且在球面上；名称 200 字、说明 20000 字、点列 100000 点、CSV 16 MB、预览 4000 万像素有上限；每份草稿至多 5000 次编辑。
- **验证**：新增 `map_api/tests/semantic.rs` 5 项、`guard` 单元测试 2 项；`tests/mcp.rs` 核对工具数。没有在真正的 MCP 客户端里试过；AI 助手没有接真实模型重跑。
- **限制**：`Anywhere` 仍是宿主自身调用与用户脚本的默认值，只有 `atlas-mcp` 限定文件夹；`generate_world` 只在空白世界里可用。

### 2026-12-03 · 新世界向导：国家数、大小差异与河流国界

- **入口**：`map_core::worldgen::generate`；`grow_countries`、`Drainage`、`streams`、`river_weight`、`river_line`。
- **国家数**：按最高平均数给各陆块分配种子（每 20 格至多一个），从不重复的候选格中挑。陆地小到容不下任何国家时保留为无主陆地。
- **核心与大小**：种子偏好低地、汇流量大、周围陆地宽的格；每国扩张速度取对数正态（0.6–1.7 倍），大小差异更像真实地图。
- **河流**：先算汇流，再沿汇流量最大的水道画河。扩张进入河格的代价按河的大小增加（最多 7 倍），大河更常成为国界。首都放在种子格（不在自己领土内时退回名称锚点）。河线向唯一的异国邻格偏移半格，首尾两点不动。
- **审查**：Codex（GPT）只读审查了这一步。采纳的建议：不重复抽样、零配额时保留陆地、河的首尾不偏移、按到线段的距离统计、局部宽度评分。
- **自动划分**：试过两处改动（名额按真实面积分配；岛屿归国土最近的单位），失败数或偏差变差，没有保留。新增 `#[ignore]` 基准 `partition::every_country_of_three_worlds_three_ways`。
- **验证**：`map_core/tests/worldgen.rs` 6 项（新增 2 项，检查数量、面积差异、最小国家、河流贴界与缺首都）；12 个种子的指标见 [性能基准](BENCHMARKS.md)。
- **限制**：`no_corner_touches` 消除角接触时可能把一国切成两块或改掉种子格（审查中给出反例，未修复）。河流贴国界的长度比例仍只有约 10%。

### 2026-12-03 · 0.2.0 以来部分模块的注释

- **范围**：只加注释，不改代码；逐文件核对差异只有新增的注释行。
  - 模块说明与条目注释：`map_core` 的 `worldview`、`world_book`、`environment/mod`、`visualization`、`diplomacy`、`pixel_art`；`map_io::checkpoints`；`map_api::automation`；`map_ai` 的 `conversation`、`providers`。
  - 只加模块说明：`map_app` 的 `worldview_ui`、`star_map/render`、`visualization_ui`、`environment_ui`、`land_move_ui`、`playback_ui`；`map_io::pdf::book_pages`；`map_perf::system`。
- **审查**：Codex（GPT）只读核对了新增注释与实现是否一致，指出约五十处概括过度或与实现不符（例如循环检查只在类型之内、撤销后 ID 可能重用、环境栅格画在陆地之上、自动保存版本只在自动写入后裁剪）。都已按实现改正，改正后仍只有注释变化。
- **尚未覆盖**：`star_chart`（含 `gravity`）、`map_render` 的 `gpu`、`gpu/glass`，`star_map/render/lunar`、`map_io::dossier`、`map_perf::report`，以及 `book_ui`、`studio_ui`、`pixel_ui`、`perf_ui` 等界面模块。

### 2026-12-03 · 强化学习方案评估

- 文档 [RL_EVALUATION.md](RL_EVALUATION.md)，分析由 Codex（GPT）主导。
- 结论：现在不做逐步决策的强化学习，也不按国家分别训练模型。先做确定性改进；再做多风格的边界评分模型（监督学习）加求解器；只有长距离的结构错误仍然存在时才考虑强化学习。
- 训练：先在本地跑通并在 3 个种子上看结果，再用云端（优先 G4；缓存好的监督训练用 A100 40 GB 即可）。文档给出 30 小时的分配。

### 2026-12-02 · 各级边界、名称与城市的层次（0.2.5 之后，未发布）

在约 830 个行政单位、720 座城市的多大洲工程上检查各级缩放，改的是 `map_app` 的画面，导出器只受国名取向一条影响。只在「按缩放显示细节」开启且不是纸张工程时生效（`Detail::graded`）；关闭后名称与符号照旧全部显示。

- **各级何时出现**（`map_detail::Detail`）：阈值不再是固定的全图倍数，而由该级单位的典型大小（面积开方的中位数）算出：单位在屏幕上约 24、34、40、44 px 时开始出现，每级至少是上一级的 1.45 倍；没有该级单位时用原来的 1.6、3.2、5.5、9.2。因此陆地只占全图一小块的世界不会过早铺满城镇。`depth(rank)` 表示放大到该级出现之后有多深。
- **边界**（`view::line_styles`）：省界偏国界色，随深度加粗到约两倍；下级界线更细、更淡；国界也随缩放略加粗。放大到城镇时仍能一眼分清省界。
- **名称**（`draw_region_labels` 等）：静止时名称只有“在”与“不在”两种（`settled`，带回差），过程由 `LabelFades` 过渡，一般不再有半透明的残影。省名用接近省界的颜色，随单位变大而加字号、加字距、略淡；单位远大于视图时淡出。国名所沿的线长过视图宽度约 1.1 倍后淡出，此前随占比略淡。名称有多个候选位置，避开城市符号并记住上次的位置。与驻地同名的单位不再写两遍；下级单位与驻地只差“地区 / 市”一类后缀时，小时只写驻地名。
- **国名**：`map_core::labels` 对陡的摆法扣分（60° 时约 34%），接近方形的国家改为横排，导出同样如此（外观参考 `v1_latest.svg` 因此重写，差异只有一个自动国名由近乎竖排变为横排；手工放置的名称不变）；屏幕上避让更多名称后仍可换小、平移、上下移；先保证出现，再尽量避开城市符号，优先避开首都。
- **城市**（`city_marks`、`draw_city_marks`、`draw_city_names`）：按级别、辖区面积排位，圆点互相压住时低级的先让位，放大后再出现；首都为环内红星，省级驻地为双环，其下为实心点、空心点。名称在右、左、上、下四处择一。首都名称先于省名放置。
- **线名、面名、符号名**：都进入同一套过渡与避让（`Name::{Line, Area, Symbol}`，`FeatureName`）。河名、线名在沿线若干固定位置中选择在视图内且不被遮挡的一处，平移时不滑动（`river_ui::part_of`）。区域名随区域大小变化，图案在放大后变淡。港口、灯塔、矿山、寺庙与山峰一样随省级出现。与城市同位置同名的符号不再重复写名。
- **自由文字**：屏幕字号 20 px 以上按 0.38 次方增长，过小时淡出。编辑标注时不受限制。
- **所在位置**（`view::draw_place_line`）：国名离开视图后，右下角写出视图中心的“国 › 省 › 地区”。
- **验证**：新增 `map_detail` 2 项、`river_ui` 1 项、`map_core::labels` 1 项测试，扩充阈值测试；`zooming_is_smooth_on_the_interface` 照旧通过，它统计的名称现在包括圆点、线名、面名。`interface_film` 增加 `ATLAS_FILM_STATIONS=经度,纬度,倍数;…`，在给定的位置静止后取图，改动前后在 12 个位置上比对过，平面与球体都看过。没有在真实窗口里由人手滚动过。
- **限制**：导出器没有同样的分级与避让，画面与导出的名称取舍会不同；未显示的城市仍按级别可被点选；后缀判断只认中文地名；手工放置的国名不会避让其他名称。
- **本地测试工程**：`worlds/` 不入库。`worlds/ithaer-2897/enriched/` 由本地示例 `ithaer_enriched` 从修订版生成（补二级行政区与驻地、人口与产值、河流、山脉、海域、铁路、航线、事件与局部视图），修订版不改。创作教程仍以修订版为准，「打开伊瑟尔三国测试工程」打开修订版。

### 2026-12-01 · 平滑缩放与标注过渡（0.2.5 之后，未发布）

参考 MapLibre GL JS 的公开源码（`placement.ts` 的 300 ms 淡入淡出与约 300 ms 一次的放置、`scroll_zoom.ts` 的目标缩放与约 200 ms 缓动、以光标为锚点）、Google 地图矢量地图的小数缩放级别，以及 van Wijk 与 Nuij 2003 年的平滑缩放平移路径，自行实现；没有复制代码。

- **缩放运动**（`map_app::zoom_motion`）：滚轮刻度与按钮只把要缩放的量加到一个临界阻尼弹簧上，逐帧还清，因此刻度之间连续、不会过冲，途中再滚一下从当前速度接着走；缩放以光标处（触控板的手势、按钮为视图中心）为不动点。平面图与球体都如此：球体的 `GlobeCamera::zoom_at` 让光标下的地面点不动（以前只绕中心缩放）。触控板与捏合的平滑增量直接作用于相机，不再经弹簧。滚轮每点的缩放量由 0.002 提到 0.004（一格约 17%，以前约 8%）。「缩放到所选」「全图」走 van Wijk 路径飞过去（先拉远、平移、再拉近），窗口改变或其他操作改动相机时会中断，拖动地图会打断飞行。
- **名称的显隐**（`map_app::label_fade`）：国名、地区名、城市名每帧把“该有多不透明”报给 `LabelFades`，实际不透明度每帧最多变化一小步（出现 0.24 s、消失 0.16 s 走完全程）：由于避让、变小、行政级别或出视图造成的任何变化都不会突变。同样优先级里屏幕上已有的名称先放置（国名再加 25% 的优先权），国名沿线的摆法（滑动位置、字距、字号）记住上次的；屏幕边上的名称只要有四成以上在内就保留，其余被裁掉而不是忽现忽隐。`map_detail::Detail` 的各级阈值提前一点（1.6、3.2、5.5、9.2 倍全图），出现的过渡从四分之一级放宽到约 0.6 级；名称随缩放略微长大（不超过 1.12 倍）。普通线路、路名、河名、山地符号、城市圆点都按同样的过渡淡入；路名与河名按线够不够长淡入。
- **密集球体**：以前缩放球体时，名称、线路与海名全部消失，停下后再出现。现在只有转动球体时才换成简化的国名，缩放时照常绘制；简化国名与正常名称之间 0.14 s 交叉淡化，且不再有方框底色。
- **验证**：新增 `frame_replay::zooming_is_smooth_on_the_interface`（在真正的界面上逐帧驱动滚轮事件，不需窗口，另开进程）：三格缩放 ×1.616，最快的一帧 3.32%，光标下的点漂移 0.0000 px，任何名称每帧的不透明度变化不超过 0.104，另检查快速缩小与平移；`zoom_motion` 5 项、`label_fade` 3 项、`map_render::camera` 的球体缩放锚点 1 项。画面用 `interface_film`（`#[ignore]`，需要显卡，离屏绘制真正的界面并写出 PNG：`ATLAS_FILM_OUT`、`ATLAS_BENCH_WORLD`、`ATLAS_FILM_LAYER`、`ATLAS_FILM_GLOBE`、`ATLAS_FILM_AT`、`ATLAS_FILM_FINE`）在伊瑟尔工程与百万三角形测试世界上看过，数字见 [性能基准](BENCHMARKS.md)；没有在真实窗口里由人手滚动过。
- **限制**：未提供关闭动画的偏好；球体用鼠标拖动转动时的简化名称保留（大世界的性能原因）；飞行路径只用于平面图，球体用球面插值；国名与沿曲线排列的手写文字仍可能相互压住（原有问题）。

- `SceneCache` 跟踪几何所需的持久化表；在相同视图上重绘时复用上帧结果。地图编辑按新旧表的差异更新受影响的网格和边线。可编辑曲线及要素图层归属的快照共享存储，撤销预算计入被替换的曲线节点。
- 桌面端按绘制图层组织要素，复用按年份计算的存续冲突。`GridIndex` 利用实际占用层级与有序列范围查询视口，横跨日界线时分别查询两段。
- 环境模型沿纬线批量采样海陆和归属；气候模型复用同一纬度、月份的计算结果。`Terrain::shade` 按纬圈换算网格间距，直接选择所需坡度分位数。
- 自动保存分别跟踪历史保存点和崩溃恢复文件的写入结果。某一目标失败时可单独重试。云目录副本可复用手动保存成功的工程数据。工程回读检查 LZ4 声明长度和地形网格尺寸，覆盖根地图与非活动画板。
- `tools/package.ps1` 显式选择脚本所在检出的 `Cargo.toml`。从其他目录启动打包也会构建与随包文档、版本号一致的源码。
- 手工摆放的国名沿用缓存路径的字号依据；光晕批量提交但逐层裁剪。在六国手工定位、2.25 倍字号的 96 帧对照中，新旧均生成 1,343,124 个顶点、3,603,234 个索引。64×1,500 步扩展创作压力测试已通过。
- 发布源码为 `3271368`，标签为 `v0.2.5-alpha`。Windows x64 ZIP 有 105 个文件，大小 51,599,790 字节，SHA-256 为 `81ec6c3f7fe3162f2dd7d9a2ccc5ab8761d50898aaea5fcdfe5c50a8381fea93`。从干净检出打包后复核了 ZIP 完整性、随附字体、工程回读与导出。

### 0.2.4 Alpha 的创作工作室改动（2026-11-23）

> `tools\check.cmd` 通过 Windows Release 构建、测试和 Clippy 检查。另用 `--locked` 复核了依赖锁定下的全工作区 Release 测试。`atlas.exe --self-test` 检查了工程保存回读、气候和 PNG、SVG、PDF 导出。桌面抽查覆盖工作室浅色与深色外观，也复查了打开教程、放大配图和返回课程时的窗口层级。
>
> 0.2.3 与 0.2.4 分别从 `c9f9afe` 与 `6704e17` 的干净检出运行 `tools\package.ps1`。两个 Windows x64 ZIP 均通过完整性检查和解压自检，确认使用随附字体。GitHub 上传后的资产大小与 SHA-256 均与本地一致。每个发布页面提供 ZIP 和 `.zip.sha256`。[0.2.3 Alpha](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.2.3-alpha) · [0.2.4 Alpha](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.2.4-alpha)

**涉及模块**包括创作工作室的界面与画布、`map_io::prefs` 外观偏好、`map_render` 玻璃材质、应用图标与 Windows 构建资源、界面翻译和软件内教程。

**创作工作室（`studio_ui.rs`）**

- 浮动工具条：「绘制」之后加入常用工具的图标按钮（`Shelf::tools`：完整版有选择、绘制陆地、领土画笔、河流、城市、标注；紧凑版有前三个）。提示写着工具名、按键与用法。原来的「选择」文字按钮去掉。撤销与重做的提示写出这一步的名称（`action_label`）。
- 「绘制」菜单改为四组图块（`studio_create`、`Entry`、`Glyph`、`tile`、`draw_glyph`）：地形与水系、国家与边界、地点与标注、整体与参考。全部 16 个非选择工具与像素画笔、整体移动和缩放、参考图、地理参考线都在里面，所以「全部绘图工具」子菜单去掉了。测试 `the_drawing_menu_offers_every_tool_but_select` 守住这一点。
- 「视角」「帮助」「更多…」改用动作表生成（`studio_action` → `action_button`），自动带快捷键、勾选状态和可用条件。「视角」增加缩放到所选、经纬网、比例尺与指北针、按缩放显示细节。新的「帮助」菜单放创作教程、快捷键一览、命令面板、伊瑟尔三国测试工程、新世界向导和远洋五国练习工程（`Act::TutorialExample`）。「更多…」增加历史记录、保存点、导出。
- 顶栏：有未保存修改时「保存」为蓝色，否则显示「已保存」；页面名有用途提示（`Page::hint`）；「查找」提示写明可找的对象。
- 工具在手时，上方工具栏最前面是「返回选择」；绘制陆地和领土画笔还有「画笔国家」菜单，列出当前分区层中存在于当前年份的顶层国家（`studio_tool_context`、`studio_brush_menu`）。
- 选中国家、地区或城市时，地图底部出现选中卡片：种类、名称、缩放到所选、属性、设为画笔国家、取消选择（`studio_selection_card`）。
- 地图上还没有陆地时显示「开始创作」卡片：绘制第一块大陆、新世界向导、伊瑟尔三国示例、创作教程，可本次关闭（`studio_welcome`、`Studio::welcome_dismissed`）。

**教程**

- 软件内「帮助 → 创作教程」改为 `docs/tutorial/ithaer/`：11 章，以本地工程「伊瑟尔星 2897 · 远洋洲与伊瑟尔三国」为例，在创作工作室里完成。章节文字在 `lessons.json`，Markdown 版在 `chapters/`。`tutorial_ui.rs` 的 `MEDIA` 与章节一一对应，底部按钮改为打开伊瑟尔三国测试工程。
- 配图（`docs/tutorial/ithaer/NN-*.png`）裁自导出器生成的 `worlds/ithaer-2897/revised/伊瑟尔三国行政详图.png` 并加标注；界面、对话框、时间轴、新增的线、旗帜和名称是绘制的示意，不是截图，图注里写明了。
- 上一版远洋五国教程（`docs/tutorial/README.md`、`chapters/`、配图与 `yuanyang.atlas`）原样保留，`ithaer_revised` 示例仍从 `yuanyang.atlas` 构建。
- 新界面文字的英文写进 `i18n.rs` 的 `EN`，教程文字的英文写进 `assets/i18n/en.json`，繁体中文写进 `zh-TW.json`；其他语言回退到英文。
- 源码自带课程文字和配图。操作练习需要单独提供本地伊瑟尔三国 `.atlas` 工程。软件先检查偏好设置中的测试工程和工程目录，再显示文件选择器。远洋五国练习工程仍随源码提供。

**已做的静态检查**：括号配平；`EN` 无重复键、英文中无中文字符；工作室中所有中文字面量都有英文；教程 11 章的编号、图片名与 `MEDIA` 一致，图片文件存在，每章至少 5 步；JSON 目录能被解析。

**第二轮（2026-11-23）：深色外观、画布与创作预设**

- **外观**：偏好设置新增 `studio_theme`（`"light"`/`"dark"`/`"system"`，默认浅色，`map_io::prefs`，旧文件读出默认值）。顶栏右侧的太阳/月亮按钮一键切换，「更多… → 外观」可选跟随系统（`ctx.system_theme()`）。颜色集中在 `studio_ui::Palette`（`LIGHT`/`DARK`），`studio_visuals(dark)` 由它生成；`studio_sync_theme` 每帧对照设置，变了才重装 visuals。专业界面的 visuals 照旧在切回时还原。
- **画布**：原来地图视图背后固定涂 `gray(40)`，平面图投影外和球体四周都是近黑色。工作室里改由 `App::paint_studio_canvas` 画渐变底色和淡点阵，独立画板下加柔和阴影；专业界面不变（`view.rs` 只在 `studio.foreground` 时调用）。并排视图的「三维球体」字样在工作室里用调色板颜色。
- **玻璃工具条**：玻璃材质采样纹理原来用固定深色清屏，地图外的部分透出来就是黑色。`GlassPatch` 新增 `dark` 与 `backdrop`，清屏色取工作室底色，着色器在深色外观下用深色调（`Material` 的占位字段改名为 `dark`，大小不变）。玻璃只用于工作室。
- **卡片与细节**：浮动工具条、开始卡片、选中卡片有柔和阴影；顶栏加了地球标记；开始卡片的首选项用强调色。
- **创作预设**（`studio_ui::Presets`）：笔触（`line_style`、`roughness`、`keep_area`）、沿边界描线、智能吸附、绘制陆地的重叠方式、填充、轮廓/涂抹这几项，两套界面各存一份，切换时互换（与视角的 `Navigation` 同一做法）。工作室默认「自然」笔触、粗糙度 0.45，其余与专业界面的默认值相同，所以专业界面的设置不受影响。
- **简化的工具选项**：绘制陆地、绘制湖泊、领土画笔、河流、城市在工作室里只显示常用选项（`studio_simple_options`）：轮廓/涂抹与画笔大小、笔触三选一、新陆地归属（无主陆地 / 归画笔国家 / 新建国家）、画笔国家、单击填满整片、沿边界描线、完成/取消。「全部选项」切换为专业界面的完整选项栏。其他工具照旧显示完整选项栏，前面加「返回选择」。
- **画笔国家菜单**加「新建国家并设为画笔」（与国家面板的新建相同，一步撤销）。
- **视角菜单**底部加「地图风格」，四个地图主题一键套用（`basemap::THEMES`，改的是文档样式，可撤销，两套界面看到同一份地图）。
- 教程第 1、2、4、5 章相应改了几句（外观按钮、地图风格、常用选项、默认笔触），`en.json` 同步换了键。

**第三轮（2026-11-23）：教程图文合一、程序图标**

- **教程**（`tutorial_ui.rs`）：去掉「操作与验收 / 阶段大图」两个标签和每步的「查看本步配图」链接。每章的配图直接排在目标说明之下、步骤之上，宽度随栏宽、高度不超过窗口的约六成，图注在图下；步骤自带配图（`figure`）时排在该步文字之下。单击图片进入大图（适合窗口 / 原始尺寸，「返回教程」或再点图片回来）。图片按名称缓存在 `Tutorial::pictures`，首次显示时才解码。
- **程序图标**：`assets/icon/`。源文件是手写的 SVG（`atlas-forge.svg`，16–32 px 用 `atlas-forge-small.svg`）：黑色圆角底、石墨色地球、香槟金的大陆（被共享国界分开）、金色环与星芒；`tools/make_icon.py` 把它们渲染成 ICO 与 PNG。窗口与任务栏图标由 `main.rs::with_app_icon` 在启动时设置；`crates/map_app/build.rs` 用 Windows SDK 的 `rc.exe` 把 `atlas-forge.ico` 编进 atlas.exe（资源管理器与快捷方式）。找不到 `rc.exe` 时只给 cargo 警告、不让构建失败（例如没有 SDK 的持续集成机器），程序照常运行。创作工作室顶栏与开始卡片用同一图标（`studio_ui::ICON_PNG`）。第三方依赖版本沿用，`Cargo.lock` 同步工作区版本号。

**补充修正**。桌面抽查发现浮动工具栏遮挡教程标题。`tutorial_ui.rs` 提高教程窗口的显示层级，使教程可以盖住浮动控件。

**待覆盖的界面场景**包括系统主题与专业界面样式还原、三维或并排视图的画布、不同窗口宽度下的工具条与英文菜单、选中卡片与时间轴和数据表同时出现、空白世界首次绘制、有比例层时的画笔国家菜单，以及打开示例工程时的未保存提示。

## 9a. 上一步：0.2.3 Alpha（源码于 2026-11-21，预发布于 2026-11-23）

> 本节依据 0.2.3 提交的说明、`README.md`、`USER_GUIDE.md`、`PERFORMANCE_RECORDER.md`、`ASTRONOMY.md` 与 `ENGINEERING_REVIEW.md` 整理。原 §10（v0.1.0-alpha）已压缩进 §13。

**做了什么**

- **陆块整体移动与缩放**（`map_core::land_move`、`map_app::land_move_ui`）：Shift+单击或"多选陆块"选多块大陆或岛屿，拖动时在球面上刚性移动整组；可"仅沿经度移动"、Shift 锁单轴、输入精确偏移。共享边界、内陆湖、归属与历史都保留，城市、图形和资料定位点随块移动。遇到以下情况会拒绝并在状态栏写明原因：与其他陆块相交、越过极点、线路只选了一端、附属要素被锁定、有固定在行星坐标上的高程栅格、陆块里有参考图的配准点。独立画板没有地理陆块，这个操作不适用。
- **彩色像素画笔**（`map_core::pixel_art`、`map_app::pixel_ui`）：每边 1–128 像素的透明画布，放置为地图标志，随工程保存，并导出到 PNG/SVG/PDF；可导入、导出透明 PNG。用到它的工程写**格式 11**。
- **性能录制**（新 crate `map_perf`，程序 `atlas-perf`）：按帧记录界面 CPU 耗时、输入、阶段耗时、系统资源；F8 标记卡顿，报告回查前 10 秒；日志按行写入，意外退出后也能生成报告。日志不含工程路径、输入文本、坐标和凭据。
- **多体引力**：自适应 Dormand–Prince RK5(4)，近距离相遇时缩短步长；轨道方向（升交点、近心点）与 J₂（格式 10）；"对照有无所选天体"的摄动比较在后台运行，可取消。
- **关闭与输入**：关闭时先关窗口，再并行收尾日志、报告和保存；Windows 优先选兼容显卡上的 Direct3D 12（设了 `WGPU_*` 变量时沿用原流程）。
- **工程审查的改动**（详见 `ENGINEERING_REVIEW.md`）：密集标签的碰撞查询改为屏幕网格（4,992 个矩形对照，11.79 ms → 0.69 ms）；要素表与图层计数共用一份清单；撤销历史改用双端队列，并计入符号像素的保留内存；工程写出时每张画板只参与一次格式判断；性能报告读入时分桶抽样（18 万帧录制的峰值工作集 33.5 → 15.1 MiB）。

**验证记录。** 0.2.3 Alpha 在 Windows 运行过全工作区 Release 测试，409 项通过。碰撞查询对照可用 `tools\cargo-msvc.cmd test --locked --release -p map_app --bin atlas label_boxes -- --include-ignored --nocapture` 复跑。

### 创作工作室与提交维护

- 工作室让画布占主区，绘图入口按常用任务组织。支持实时模糊海陆底图、一键新建空白画板、Ctrl+F 查找、键盘跳转、二维与球体并排、紧凑菜单和减少透明度。入口和操作见 [创作工作区](CREATION_WORKSPACES.md)。
- 改版的 Windows 全工作区 Release 测试有 413 项通过。桌面实测覆盖了中文查找与定位、空白画板新建和撤销、英文界面 200% 缩放、属性面板收放和透明度偏好保存。
- 仓库先前的局部 Git 配置使用了占位作者「你的名字」。仓库身份已设为 UnknownGlyph 及其 GitHub noreply 邮箱。0.2.3 的源码提交 `c9f9afe` 修正了原提交 `0654635` 的作者和提交者，源码树、说明和时间保持一致。原提交保留在 `backup/before-author-fix`。
- 交接要求已写进 [仓库协作说明](../AGENTS.md)。每次交付时记录实际验证和待办，提交时随改动一起提交。

## 11. 未完成、未验证与已知问题

**未验证**

- 0.2.4 Alpha 的界面抽查范围和待覆盖场景见 §10。跟随系统主题、窄窗口和高负载交互仍需专项验证。

- 持续集成（只跑 Windows）在公开仓库上通过（最近一次为 2026-11-25 的 `99767aa`：构建、全部测试、clippy）；Linux/macOS 能否编译未知。
- MCP 服务器没有在真正的 MCP 客户端里试过（只有自动测试）。
- 未在界面上实测：删除图层、移出图层、跨窗口粘贴、剪切、旋转/缩放的"应用"按钮、最近文件菜单、"启动时打开上次的文件"、界面缩放滑块、极地国家的选中外框与名称位置（有自动测试）、曲线的导出（点是派生的，导出代码未改，由已有导出测试间接覆盖）；样式部分的"复制样式/粘贴样式"菜单、色板（加入、取自地图、在编辑器中选色）、样式的改名/复制/删除/排序、区域与文字样式的编辑器（核心逻辑都有自动测试）。

- 0.2.x 模块的数据归属和测试入口见 [架构索引](ARCHITECTURE.md)。多画板、资料、星图和像素标志已有组合回归；气候与环境求解继续使用专项样本。

**已知问题与限制**

- （0.2.x，据 `ENGINEERING_REVIEW.md`）`App` 同时持有文档和大量交互状态；历史内存预算对子画板、嵌套附件、共享数据的估算口径不一致；工程仍整体序列化（17 MB 工程约 78 ms 写、86 ms 读）；长录制中的精确分位数样本仍会增长。
- 陆块移动默认采用球面旋转。等比缩放使用连续经纬度坐标。有固定高程栅格的地图会拒绝陆块变换。

- 图层只决定图层之间的上下；同一图层内仍是区域在下、线路其次、文字与符号在上。导出时文字总在所有形状之上，应用里文字随图层叠放。
- 环形陆地（极点处另有国家或湖）在 0° 经线与日界线处各有一条同国的内部线；导入时洞包围极点的多边形不支持；穿过极点的边界画不出来。
- 国家、地块、城市仍是各自单选，没有并入统一选择；参考图、分区层没有并入图层栈。
- Clippy 仍报告类型复杂、可简化的条件和测试书写风格等提示，按影响及对应源码逐项处理。
- 自动划分：一次一个方案；网格痕迹；大岛与细长半岛的面积均衡较差；不能划分无主陆地；在有极地大陆、跨日界线国家的复杂世界里仍有相当一部分尝试被拒绝（多为叠加运算在极点与日界线附近重建失败；文档不变）。
- 新世界向导：消除角接触时可能把一国切成两块（见 §10 2026-12-03）。
- 超大工程：关闭时的保存在界面线程上同步进行，1 GB 工程约 5 s 无响应；编码为单线程；正文超过 4 GiB 无法保存（LZ4 块长度为 32 位）。备份在不支持硬链接的文件系统上退回复制。
- 一万个国家时缩放每帧仍约 10 ms 花在国名排序与淡入状态上。
- 米级近景：底图仍有约 1 m 的 f32 误差；不画海岸晕带与经纬网；平滑边的拾取与吸附按存储的折线进行（见 §10 的 2026-12-04）。
- 城市平面：导出没有街名与图例项，没有 Shapefile；没有路网拓扑；生成不避开水面；拾取逐个扫描（见 §10 的 2026-12-09、2026-12-11）。
- 插件：外部程序不在沙箱里；插件不能加绘图工具或面板；钩子只有打开与保存；参数表单只有五种类型；说明文字只有中文；只在离屏界面与自动测试中验证（见 §10 的 2026-12-12）。
- 速写画笔：读法是固定规则，不看笔画形状；圈不能自相交；新国家的边界不加自然曲折；群岛、城镇等的说明只有中文；只在离屏界面里用模拟鼠标验证过（见 §10 的 2026-12-12）。
- 所圈即生成：后台生成，但计算本身不能中途取消（过期结果丢弃）；地面条件不含气候与土壤；岛屿和湖泊不命名（见 §10 的 2026-12-09）。
- 合理性检查：说明文字只有中文；阈值固定，不随年代变化；"忽略"只在本次运行中有效，不写入工程（见 §10 的 2026-12-11）。
- 工程格式：没有降级导出；含城市平面（格式 13）或平滑边（12）的工程需要 0.3.0，在 0.2.5 及更早的发布版中打不开。以后提升格式时，在 `map_io::project::RELEASES` 加上新发布版，保存时才会正确提示哪些版本能打开。
- 气候：与地球对照仍有偏差（印度季风到不了内陆、大陆东岸夏季偏干、西欧冬季偏冷、亚马孙与刚果算成热带草原）；气候界面的图层名与柯本类名未翻译（见 §10 的 2026-12-10）。
- GeoJSON 导入：在 ±180° 被切开的多边形两侧会被当成同一条线，需先把点移开。
- 道路：不考虑已有道路、出城同向的路会部分重叠、不生成航线。
- 区域只能点在边线上选中（点在内部会平移地图）。
- 样式只覆盖线路、斜线区域、地图文字、符号的外观；河流沿用底图的河流样式；国家标注、城市、边界线没有命名样式。色板只是调色板，改色板里的颜色不会改变用过它的样式（不是"全局色"）。
- 符号样式只含大小与颜色，不含种类。
- 字体不嵌入工程；城市名、图例、标题仍用默认字体（随附的 Noto Sans SC，只有常规字重）；没有粗体字形的字体显示为常规字形。
- 国家名称：弯曲或铺开的名称在 SVG 中逐字写出（搜不到整个名称）；导出时国名尽量避开城市的点（避不开时压在点上）；拥挤的导出中河流与线路名、城市名可能被省去；拖动自动名称会变成直的手动名称；名称在球面边缘附近（压缩到 55% 以下）不画。

## 12. 下一步建议（按顺序）

0. **扩大创作工作室的界面验证**。按 §10 中待覆盖的场景检查，必要时用真实截图替换教程中的示意图。
1. **核心制图与集成覆盖**。优先补可复现的极区、日界线和跨对象编辑用例。功能演进时在架构索引更新数据归属，并记录其对撤销、格式及跨画板保存的影响。
2. **按 `ENGINEERING_REVIEW.md` 的顺序**：
   - 先守住文件与交互契约：同一组 PNG/SVG/PDF 的导出对照，根地图、子画板、非活动画板的格式回读（含像素素材的剪贴板往返已于 2026-11-27 补上）。
   - 再从拾取、选中、拖动、撤销入手，逐步把编辑状态从 `App` 中拆出来。
   - 用真实项目的性能录制决定规模优化。
   - 最后扩大到 Linux 和 macOS。
3. **交付记录**。分别记录源码推送和发布包。发布时从对应提交构建便携包，核对远端标签、附件和 SHA-256。
4. **M11 余项**：在应用内用 AI 助手完整跑一次任务；任务范围、暂停与接管；草稿在地图上的直接预览。
5. 叠加运算在极点与日界线附近的稳健性；细节层次；层级标注（省名）；道路考虑已有道路与航线。
6. 清理 clippy 旧警告。
6a. **插件**：在真实窗口里走一遍安装、允许、运行、取消与钩子；参数表单加下拉选项与文件选择；风险与冲突说明的英文；考虑更多钩子事件（编辑后、导出前）与只读的面板扩展。
7. 超大工程：关闭时的保存移到后台线程并显示进度；分块并行压缩（需要新的工程格式）。
8. 向导：修正角接触清理切断国家的问题；再按 [强化学习评估](RL_EVALUATION.md) 的 M0 做多风格的评测集。

## 13. 更新日志

- **2026-12-12** 插件系统：插件管理器（安装、启用、风险与权限、冲突检测、允许与指纹、后台运行与草稿预览、取消）、外部程序协议、打开/保存时的钩子、插件快捷键、菜单、命令面板项与样式；`edit.set_style`；`atlas-script --plugin-check` 与 `--allow-program`；[开发手册](PLUGINS.md)与三个示例插件。见 §10。
- **2026-12-12** 地理生成提速约 3–4 倍（汇流无洼地时免填洼、并行、邻格表），自然色设色图约 5 倍；设色图不再因与形状无关的编辑而重画。见 §10。
- **2026-12-12** 为已有地图生成地理：陆地高程（河流侵蚀、地图上的山峰与山脉）、海底、补充河流与气候，不动任何已画的形状；地形设色（分层设色、自然色、气候类型、水深），界面与导出都有图例；`edit.generate_geography`、`edit.set_relief`。见 §10。
- **2026-12-12** 速写画笔（N）：一笔按落点画成陆地、扩张、国家、地区、湖、河流、国界、道路或城市，自动命名与配色，卡片可换成其他读法或撤销；工作室工具条、「绘制」菜单与「开始创作」卡片首选它；`edit.sketch`。见 §10。
- **2026-12-11** 0.3.0 Alpha：版本号、发布表与 README；Windows x64 便携包与 SHA-256。见 §10。
- **2026-12-11** 按工程审查补齐：街区进入 PNG/SVG/PDF 与 GeoJSON；撤销预算计入城市平面；关于窗口与保存提示标出构建、可读格式与发布版能否打开；圈选与街区预览在后台生成并按所示结果应用；合理性检查可选字段、停用规则、逐条忽略，区分留空与 0，检查首都与外交关系的年份。见 §10。
- **2026-12-11** 按工程审查修复：城市要素按年移除不改过去；移动陆块携带街区；侵蚀世界的划分改画网格区域；预览与合理性报告随画板、年份、分区层失效。见 §10。
- **2026-12-11** 世界的合理性检查：位置、人口与城市规模、人均经济总量、城市与气候是否相称，每条写出地球上的常见范围；「工具 → 合理性检查…」与 `checks.run` 的 `plausibility`；强化学习评估补充地形、气候、圈选生成与合理性判断。见 §10。
- **2026-12-10** 开发后整体审查，复现城市历史误删、陆块变换遗留街道、默认侵蚀后划分失败、城市撤销预算和发布包读档差异。功能补齐、性能优化及验收顺序见 [工程审查](ENGINEERING_REVIEW.md)。
- **2026-12-10** 地形与气候：向导的河流侵蚀（流水侵蚀定律的平衡地形）；气候模型改为季节能量平衡加水汽收支，常数在粗略地球上拟合并有对照测试；新增柯本–盖格分类图层。见 §10。
- **2026-12-09** 所圈即生成：圈出范围后识别陆地、归属、城市、河流与高度，推荐并预览城镇、岛屿、聚落与道路（按地面条件选址、按位序—规模写入人口）、湖泊、林地或山地，一步应用与撤销；接口 `area.survey`、`edit.fill_area`。见 §10。
- **2026-12-09** 城市街区：米级的街道、建筑与地块，圈选范围自动生成街道网格、街区、地块与建筑并估算居民与岗位（预览后应用），城市的街区画板；画点吸附、直角与整米；米级以外画的形状存为曲线；脚本与 AI 的城市平面操作；工程格式 13。见 §10。
- **2026-12-04** 平滑边界与米级缩放：向导生成的边界与河流画成曲线，切割时继承；AI 画陆地、湖泊、河流默认加自然曲折（`outline`）；平面图与球体可放大到厘米级，每像素小于 10 m 时在 CPU 上按 f64 重建视图周围的几何；工程格式 12。见 §10。
- **2026-12-03** 三分钟介绍短片（14 个镜头，含公开地理数据与 1812 年战役）；一万个国家时国名与列表提速，超大工程保存的备份改用硬链接，面积缓存随面保存；AI 接口增加地理查询、高层编辑与写文件限制；向导的国家数、大小差异与河流国界；部分模块补注释；强化学习方案评估。见 §10。
- **2026-12-03** 介绍短片：`interface_tour` 离屏录下真实界面的七个镜头，`tools/tour_video.py` 加片头、字幕、配乐与转场合成成片。见 §10。
- **2026-12-02** 各级边界、名称与城市的层次：各级按单位在屏幕上的大小出现；省界随缩放加粗并与下级区分；国名、省名在放得过大后淡出，右下角写出所在位置；名称避让城市、同名不重复，河名、面名、符号名一并过渡；城市按级别换符号、让位；自由文字字号有上限。见 §10。
- **2026-12-01** 平滑缩放与标注过渡：滚轮与按钮的缩放改为临界阻尼弹簧、以光标为中心（球体也是），「全图」「缩放到所选」平滑飞行；国名、地区名、城市名的显隐限速淡入淡出，位置与摆法保持稳定；各级细节、线路、名称平滑出现。密集球体缩放时名称不再消失。参考与数据见 [工程审查](ENGINEERING_REVIEW.md)、[性能基准](BENCHMARKS.md)。
- **2026-11-27** 像素标志的剪贴板往返：粘贴出的图案改用地图中已有的相同图案，同一次粘贴中相同的图案只留一份（`Document::paste_features`），与重新打开工程时一致；新增往返测试。[工程审查](ENGINEERING_REVIEW.md)
- **2026-11-25** 本地复核五项外部意见。集中管理 13 个手势状态，修复跨画板残留，增加语言包质量门槛，改用 Windows HTTP 管道传输和等待时间显示，并补充百画板存储基准及跨模块随机往返测试。[逐项结论](ENGINEERING_REVIEW.md)

- **2026-11-25** 0.2.5 Alpha：大地图分屏和多图层绘制、视口查询、编辑后的几何刷新、气候与局部环境生成、自动保存重试和坏档校验。测试口径及复跑入口见 [性能基准](BENCHMARKS.md)。
- **2026-11-25** 收敛桌面选区与 GPU 相机缓存、工程恢复与导出、MCP 工具目录及 AI 会话构造。录制线程减少空闲唤醒，打包保留调用方环境，Windows CI 与本地共用检查入口。行为对照、实测数据和平台范围见 [工程审查报告](ENGINEERING_REVIEW.md)。
- **2026-11-23** 世界生成与行政区划分共用一次扫描的网格轮廓追踪。新旧结果在 19,683 种小网格上完全一致。第一批审查的 64 种子扩展压力测试通过，第二批的常规检查与自检通过。[工程审查](ENGINEERING_REVIEW.md)
- **2026-11-23** 开始全项目代码审查。合并原子保存和历史视图刷新路径，单地块查询省去逐层重建，二维和球体复用渲染分块，性能报告保留精确统计。Windows 检查、GPU 离屏回放与 API 对照通过。处理范围、性能数据和下一批路径见 [工程审查](ENGINEERING_REVIEW.md)。
- **2026-11-23** 在 GitHub Releases 发布 0.2.3 和 0.2.4 Alpha，分别提供 Windows x64 便携包与 SHA-256 校验文件。更新 README 下载入口。
- **2026-11-23** 建立 0.2.4 Alpha 源码提交，更新版本号并记录 Release 测试。修正浮动地图工具栏遮挡教程窗口的问题。
- **2026-11-23** 教程图文合一；新的程序图标（窗口、任务栏与 exe 文件图标）。
- **2026-11-23** 创作工作室第二轮：深色外观与跟随系统、工作室画布与玻璃底色、卡片阴影、两套界面分开保存的创作预设、简化的工具选项、视角菜单中的地图风格。
- **2026-11-22** 创作工作室：图标工具条、按任务分组的绘制菜单、带快捷键的视角与帮助菜单、返回选择与画笔国家、选中卡片、空白地图的开始卡片；软件内教程改为以伊瑟尔三国为例的 11 章（`docs/tutorial/ithaer/`）。
- **2026-11-22** 修正 0.2.3 Alpha 的 GitHub 提交作者并核对源码树，保留旧提交备份。补齐 0.2.0–0.2.3 与工作室交接，复核既有测试日志，把每次更新交接的要求写入 AGENTS.md。
- **2026-11-22** 创作工作室重做三步（本地）：实时玻璃材质、任务控件与项目查找、布局打磨与"减少透明度"。
- **2026-11-21** 0.2.3-alpha（源码）：陆块整体变换、像素画笔、性能录制、多体引力与关闭流程改进、工程审查。
- **2026-11-21** v0.2.2-alpha 发布：两套界面同窗口热切换、脚本步骤回放、模板、实色笔触；发布说明称 389 项测试通过。
- **2026-11-20** v0.2.1-alpha 发布：创作工作室、世界观、环境生成、可视化、视频、云目录副本；发布说明称 385 项测试通过。
- **2026-11-20** v0.2.0-alpha 发布：保存点、五国示例、世界资料与画板、星图、气候、多服务商 AI、脚本与插件。
- **2026-11-17** v0.1.0-alpha：导出中国名优先于河流与线路名（`scene::build_scene` 的放置顺序、滑动与缩小，`path_text::along_path_shifted`）；随附 Noto Sans SC（wght=400 静态实例，`map_io::fonts::{BUNDLED, bundled_dirs}`）；MIT；`package.ps1` 重映射路径；317 项测试通过。
- **2026-11-17** 仓库所有者的 GitHub 用户名改为 UnknownGlyph：公开仓库现为 https://github.com/UnknownGlyph/atlas-forge，README、`Cargo.toml`、交接报告与发布说明中的链接随之更新。
- **2026-11-17** 持续集成在 GitHub 上首次全部通过：修正了测试程序找不到随附字体（较新 cargo 的目录更深）与工具名称在并行测试中被翻译的两个问题；`cargo test` 加 `--no-fail-fast`。
- **2026-11-17** 公开仓库的贡献者：Claude（不写具体模型）、仓库所有者（第二）、ChatGPT；README 与发布说明同步。
- **2026-11-17** M11 续：草稿上的画陆地、挖湖、画河工具，`--blank` 与 `--turns`；Gemini 与 DeepSeek（思考 max）各从零创建一个世界。
- **2026-11-17** M11：草稿上的编辑与 MCP 写工具、`map_ai` 助手（Gemini 与 OpenAI 兼容）、`atlas-agent`、应用内 AI 助手；Gemini 与 DeepSeek 各完整实测一次。
- **2026-11-16** M10 第一步（Windows）：自检、打包脚本与 zip、自动备份、启动失败提示、英文界面（命令/菜单/工具）、文件关联按钮、中英文用户手册。
- **2026-11-16** M8 第五步（M8 完成）：区域图案山地与森林、线路装饰山峰与树木（沿线散布）。
- **2026-11-16** M8 第四步：三百万三角形世界中国名绘制 5.9 → 0.6 ms（字号阶梯）；`ATLAS_PROFILE` 每帧计时与 `ATLAS_BENCH_KEEP`。
- **2026-11-16** M8 第三步：所见即所得的版式视图——拖放标题、图例、比例尺、指北针，插图框（PNG/SVG/PDF），标题随页面放大。
- **2026-11-16** M9 收尾：道路与旅行（道路网生成、沿线路的旅行天数）、按文化的名称风格；修复合并造成的上级自环、极地国家的划分。
- **2026-11-16** M9 第四步（M9 完成）：自动划分（新国家或省，预览后应用，带洞绘制、只平滑新画的线）、国名覆盖整个层级、同种子生成完全相同的世界；叠加运算把输出吸回精确坐标（所有绘制受益），支持带洞的多边形。
- **2026-11-16** M9 第三步：新世界向导（大陆、国家、河流、首都、随机历史）、地形与晕渲（应用与 PNG/SVG/PDF 导出）。
- **2026-11-16** M9 第二步：事件时间线（事件、时间轴标记、编年表 Markdown）。
- **2026-11-16** M9 第一步：名称生成器（6 种风格、7 种对象）、自动配色（各年相邻国家不同色）、自定义纪年（只改显示）。
- **2026-11-16** M8 第二步：PDF 导出（矢量，文字为字形轮廓）、视图上的比例尺与指北针、导出范围预览。
- **2026-11-16** M8 第一步：地图主题（现代、古典图集、羊皮纸、深色），国家颜色色调、海岸晕带、随文字颜色变化的光晕；各步详细记录改为移入 `docs/STEPS.md`。
- **2026-11-16** M7 第九步（M7 完成）：填充桶、按属性选择、智能吸附与参考线；局部视图的压力测试、区域外名称变淡、导出此局部。
- **2026-11-15** M7 第七步：国家名称沿国土主轴弯曲（`LabelPath`），球面上贴合曲面，导出同样弯曲。
- **2026-11-15** M7 第八步：局部视图（地区 + 年份，独立于图层；淡化区域外、红线标出易手土地、变化摘要、播放）。
- **2026-11-15** M7 第七步：国家名称沿国土主轴弯曲（`LabelPath`）、平面图上沿线弯曲、球面上贴合曲面，字距、柔和光晕、避开城市的点；导出同样弯曲；SVG 参考图有意重写。
- **2026-11-15** M7 第六步：字体（系统字体列表、国家名称/地图文字/文字样式的字体与粗体、导出按字体绘制）。
- **2026-11-15** M7 第五步：样式系统（命名样式、色板、吸管、复制/粘贴样式、常用样式预设）与导出图像回归测试；修正导出 SVG 不确定的顺序。
- **2026-11-13** M7 第四步：曲线与钢笔工具。曲线是源、要素的点是细分结果（`Document::curves`）；直接改点时变回普通线、移动复制时带着曲线重新细分；钢笔工具 P、锚点与控制柄编辑（选择/钢笔/编辑顶点工具）、曲线面板。详见 `ARCHITECTURE.md` M7 第四步。
- **2026-11-13** 首次撰写本交接报告（M7 第四步：曲线与钢笔工具）。此前各步的详细记录见 `ARCHITECTURE.md`：M6 第一至八步（2026-11-10 至 11-11），M7 第一至三步（2026-11-11 至 11-12）。
