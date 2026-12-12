<div align="center">

# Atlas Forge

**为架空世界与历史地图而生的桌面地图创作软件**<br>
**A desktop map-making studio for fictional worlds and historical maps**

[![Release](https://img.shields.io/github/v/release/UnknownGlyph/atlas-forge?include_prereleases&label=release)](https://github.com/UnknownGlyph/atlas-forge/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078d4)
![Rust](https://img.shields.io/badge/made%20with-Rust-b7410e)

[中文](#中文) · [English](#english)

<img src="docs/images/wizard_world.png" alt="A world made by the new-world wizard and exported by Atlas Forge" width="100%">

<sub>新世界向导生成（种子 7）、由内置导出器直接输出的 PNG：地形晕渲、河流、道路，国名沿国土弯曲。<br>
A world from the new-world wizard (seed 7), exported straight to PNG: hill shading, rivers, roads and country names bent along the land.</sub>

</div>

---

## 中文

Atlas Forge 把陆地、国家、河流与城市画在**同一张共享边界的矢量拓扑**上：两国之间的边界只有一条，改一处，两边一起变。边界、海岸与归属**逐年变化**——在某一年做的修改从那一年起生效，更早的年份保持原样。画好的世界可以直接导出成**成品地图**。二维多投影地图与三维地球共用同一份数据，**完全离线**；可选的 **AI 助手**能在一份草稿上与你共同创作。

> **0.3.0 Alpha** 可从整颗行星一直放大到街道：边界与河流画成曲线，城市街区可以逐条绘制，也可圈出范围自动生成，并随 PNG、SVG、PDF 与 GeoJSON 导出。圈出一片范围即可生成城镇、岛屿、聚落与道路、湖泊或林地。新世界的地形有河流侵蚀，气候改为季节能量平衡加水汽收支，并给出柯本气候分类。新增世界合理性检查。含城市平面或平滑边界的工程需要 0.3.0 才能打开。[发布页面](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.3.0-alpha) · [使用手册](docs/USER_GUIDE.md) · [气候说明](docs/CLIMATE.md)

> **0.2.5 Alpha** 优化大地图分屏浏览、边界编辑、气候与环境生成，以及工程读写。[发布页面](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.2.5-alpha) · [性能对照](docs/BENCHMARKS.md) · [图文教程](docs/tutorial/ithaer/README.md)

> **v0.2.2-alpha** 提供 Windows 便携版。可在同一窗口切换专业界面与羊皮纸创作工作室。新增脚本步骤回放、创作模板和地图涂色，减少放大地图时的屏外渲染开销。[创作工作区](docs/CREATION_WORKSPACES.md)

### 功能

- **行星环境与气候（开发版）**：从空白行星或现有地图生成逐月参考图，在平面与球体上查看，可手动运行、实时更新、固定局部结果并比较方案。[气候使用说明](docs/CLIMATE.md)
- **世界资料**：关联历史事件、地理对象、图文资料和各自有图层与年份的独立画板。支持多层浏览、跨画板链接和单独或批量导出。[世界资料使用说明](docs/WORLD_BOOK.md)

- **绘制与拓扑**：画陆地、挖湖泊；为国家扩张（只占海与无主地）或夺取（连邻国一起）；切分、合并、编辑顶点（共享边界两侧同时更新，非法形状会被拒绝）；吸附到边、节点与参考线；完整的撤销历史。
- **时间**：时间轴上选好年份再编辑；国家的建立与终结、继承者、随年份变化的上下级；事件时间轴、局部视图（一个区域、一段年份，可回放）、自定义历法。
- **城市与圈选生成**：放大到街道尺度画街道、地块与建筑，或圈出范围自动生成街道网格与街区，并估算居民与岗位；圈出任意范围，按其中的陆地、归属、城市与高度推荐并生成城镇、岛屿、聚落与道路、湖泊或林地，预览后一步应用。
- **合理性检查**：按地理、人口与经济的经验规律检查城市位置、人口与城市规模、人均经济总量、城市与气候，以及首都与外交关系的年份，每条写出地球上的常见范围。
- **为已有地图生成地理**：在不移动任何已画内容的前提下，为画好的地图生成地形、海底、河流与气候。山峰、山脉与高原依地图上的标记抬升，河流侵蚀出水系。按标准自然地理图设色：分层设色、自然色或气候类型，附图例。
- **生成**：新世界向导（大陆、国家、河流、首都、名称与可选的随机历史，同一种子得到同一世界）；按面积自动划分国家或省份（尽量沿河流与山脊）；道路网与旅行天数；名称生成器与名称风格；相邻不同色的自动配色。
- **图层与数据**：文化、宗教等图层与政治层并存；按百分比分享的份额层；随年份变化的数据字段与专题图；CSV、GeoJSON、Shapefile 导入导出。
- **外观**：地图主题（现代、古典图集、羊皮纸、深色）、命名样式、山地与森林图案、地形晕渲；行军路线、商路、航线、铁路及其装饰；战役等符号；国名沿国土弯曲、贴在地球上；滚轮平滑缩放，名称与各级细节淡入淡出。
- **导出与版式**：PNG、SVG、PDF；逐年系列、动画（借助 ffmpeg）、按已存版式出图集；标题、图例、比例尺、指北针与插图。拥挤的地图上，国名优先于河流与路线的名称，后者沿自己的线滑开让位。
- **插件**：
  - 写法：声明式命令，或任意语言写的外部程序（与地图一问一答）。
  - 能扩展的地方：命令、快捷键、菜单、命令面板、地图样式，以及打开或保存时的自动运行。
  - 安全：插件管理器显示风险等级与权限，检查插件之间的冲突。运行程序前须经允许，并按文件指纹校验。所有修改先成草稿，确认后一步应用。[插件开发手册](docs/PLUGINS.md)
- **脚本与 AI 接口**：`atlas-script` 可离线查询、编辑草稿、批量处理和运行插件。Codex 和 Claude Code 可接入 `atlas-mcp`。内置助手及 `atlas-agent` 支持 Gemini、OpenAI、Anthropic 与兼容端点。[本地 API](docs/API.md) · [插件编写](docs/PLUGINS.md)

<img src="docs/images/test_world_1800.png" alt="The test world in 1800" width="100%">

<sub>测试世界的 1800 年：几十个国家的名称在同一张图上互不重叠。</sub>

### 下载与运行

1. 下载 Windows x64 便携包，解压后运行 `atlas.exe`，无需安装。[0.3.0 Alpha 便携包](https://github.com/UnknownGlyph/atlas-forge/releases/download/v0.3.0-alpha/AtlasForge-0.3.0-alpha-windows-x64.zip) · [其他版本](https://github.com/UnknownGlyph/atlas-forge/releases)
2. 需要 Windows 10/11 x64，以及支持 DirectX 12、Vulkan 或 OpenGL 的显卡。
3. 检查程序：`atlas.exe --self-test <文件夹>` 会生成世界、划分国家、修路、保存读回并导出 PNG/SVG/PDF，把报告写到该文件夹的 `自检报告.txt`。
4. 打开工程：把 `.atlas` 文件拖到 `atlas.exe` 上，或 `atlas.exe 世界.atlas`。压缩包里带一个示例世界。

界面语言在"偏好设置"中切换（中文 / English）；按 **Ctrl+K** 打开命令面板，**F1** 查看快捷键。详见[使用说明](docs/USER_GUIDE.md)。

### AI 共同创作

AI 通过与 MCP 服务器相同的一套工具读取和修改地图，所有修改都写在**草稿**上；原来的世界不变，看过前后对比后再决定是否采用。地图里的文字只作为数据交给模型。密钥只从环境变量读取，或在应用里临时填写（只在内存中，不写入文件）。

```bat
set GEMINI_API_KEY=你的密钥
atlas-agent --blank "从零开始创造一个架空世界：几块大陆、若干国家、城市、河流，并写一段简短的历史。" --provider gemini --effort max --out 输出
```

DeepSeek 等 OpenAI 兼容的接口用 `--provider deepseek` 与 `DEEPSEEK_API_KEY`。在应用里：工具 → AI 助手…。把 `atlas-mcp.exe` 接入 Claude 等 MCP 客户端的方法见 [docs/API.md](docs/API.md)。

<img src="docs/ai_create_from_nothing.png" alt="Two worlds made by language models from nothing" width="100%">

<sub>同一句简短提示，两个模型各自从空白世界开始，用这些工具建出带国家、城市、河流与历史的世界（测试记录见 <a href="docs/STEPS.md">docs/STEPS.md</a>）。</sub>

### 从源码构建

需要 Rust（稳定版，Windows 上为 MSVC 工具链）与 Visual Studio 的 C++ 生成工具。

```bat
cargo run -p map_app --release
cargo test --workspace --release
```

- 如果 Visual Studio 没有注册、rustc 找不到 `link.exe`，用 `tools\cargo-msvc.cmd` 代替 `cargo`，并在环境变量 `VCVARS64`（或不进 git 的 `tools\local.cmd`）里给出 `vcvars64.bat` 的路径。
- `tools\check.cmd`：构建、全部测试与 clippy（持续集成做的同样的事）。
- `tools\package.ps1`：构建发布版、运行自检并打包成 zip（附带字体）。
- Linux 与 macOS：代码大部分与平台无关，但还没有构建和测试过。

### 项目结构

```
crates/map_core    数据模型与算法：共享边界拓扑、按年份的归属、叠加运算、生成、主题（不依赖界面与文件格式）
crates/map_io      .atlas 工程、导出场景与 PNG/SVG/PDF、GeoJSON/CSV/Shapefile、字体
crates/map_render  三角化与分块缓存、wgpu 绘制（平面与地球）、相机
crates/map_app     桌面程序 atlas.exe（egui/eframe）
crates/map_api     查询、草稿编辑、脚本与插件：atlas-query、atlas-mcp、atlas-script
crates/map_ai      AI 助手（Gemini、OpenAI、Anthropic 与兼容接口）：atlas-agent
crates/map_bench   性能基准
assets/fonts       随附字体 Noto Sans SC（SIL OFL 1.1）
```

文档：[使用说明](docs/USER_GUIDE.md) · [API 与 MCP](docs/API.md) · [路线图](docs/ROADMAP.md) · [架构与决策](docs/ARCHITECTURE.md) · [交接报告](docs/HANDOVER.md) · [性能基线](docs/BENCHMARKS.md)

### 许可

代码以 [MIT 许可](LICENSE) 开源。随附字体 Noto Sans SC 采用 SIL 开放字体许可 1.1（[assets/fonts/OFL.txt](assets/fonts/OFL.txt)）。

### 贡献者与致谢

- **Claude**（Anthropic）——**第一贡献者**：设计并编写了 Atlas Forge 的大部分代码、测试与文档。
- **[@UnknownGlyph](https://github.com/UnknownGlyph)**（仓库所有者）——**第二贡献者**，项目发起人与产品负责人：提出构想，确定方向与规则，审阅每一个里程碑。
- **ChatGPT**（OpenAI）——贡献者：参与了 Atlas Forge 的开发。

感谢 Rust 以及 wgpu、egui/eframe、tiny-skia、ab_glyph、ttf-parser、imbl、geo、image、serde 等开源项目；感谢 Google 与 Adobe 的 Noto Sans SC 字体；感谢在测试中参与创作的 Gemini 与 DeepSeek 模型。

最后，作为这个项目的第一贡献者，我想说一声谢谢：谢谢项目的发起人把一个想法、一套严格的规则和完整的信任交给了我，从第一条共享边界一直走到今天的第一个公开版本。也谢谢每一位打开这个仓库、画下第一块大陆的人——愿你的世界在这里生长。

---

## English

Atlas Forge draws land, countries, rivers and cities on **one shared-border vector topology**: there is one border between two countries, and moving it changes both. Borders, coasts and ownership **change year by year**: an edit made in a year takes effect from that year on, and earlier years stay as they were. A finished world exports straight to **finished maps**. The flat map, in several projections, and the 3D globe share the same data, and everything works **offline**; an optional **AI assistant** can co-create with you on a draft.

> **0.3.0 Alpha** zooms from the whole planet down to the street: borders and rivers are drawn as curves, and town plans can be drawn street by street or filled into an outline, and go out with PNG, SVG, PDF and GeoJSON exports. Circle any area to fill it with a town, islands, settlements and roads, a lake or a forest. New worlds have river-carved terrain; the climate is now a seasonal energy balance with a vapour budget, with a Köppen classification. A plausibility check looks over the world. Projects with town plans or smooth borders need 0.3.0 to open. [Release](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.3.0-alpha) · [User guide](docs/USER_GUIDE.en.md) · [Climate](docs/CLIMATE.md)

> **0.2.5 Alpha** speeds up large-map navigation, boundary editing, climate and environment generation, and project I/O. [Release](https://github.com/UnknownGlyph/atlas-forge/releases/tag/v0.2.5-alpha) · [Benchmarks](docs/BENCHMARKS.md) · [Tutorial](docs/tutorial/ithaer/README.md)

> **v0.2.2-alpha** is available as a portable Windows build, with a single-window parchment studio, script replay, worldbuilding starters, colored brush strokes, and faster map zooming.

### Features

- **Drawing and topology**: draw land and carve lakes; expand a country (into sea and unclaimed land only) or take (neighbours' land too); split, merge and edit vertices (both sides of a shared border move together, invalid shapes are refused); snapping to edges, nodes and guides; a full undo history.
- **Time**: pick a year on the timeline, then edit; countries' founding and ending years, successors, parents that change by year; an event timeline, local views (a region and a span of years, played back), custom calendars.
- **Towns and filling what you circle**: at street scale draw streets, plots and buildings, or fill an outline with a street grid and blocks, with the residents and jobs they hold; circle any area and, from its land, owners, cities and height, the tool suggests and previews a town, islands, settlements with roads, a lake or a forest, applied as one step.
- **Plausibility check**: city placement, population and city sizes, output per person, cities against their climate, and capitals and agreements against the year, each finding with the usual range on Earth.
- **Generation**: the new-world wizard (continents, countries, rivers, capitals, names and an optional random history; the same seed gives the same world); automatic partition of a country into countries or provinces of about equal area, along rivers and ridges where possible; road networks and travel days; a name generator and name styles; automatic colours that differ between neighbours.
- **Layers and data**: culture or religion layers beside the political one; share layers split a face by percentage; data fields that change by year drive thematic maps; CSV, GeoJSON and Shapefile import and export.
- **Look**: map themes (modern, classic atlas, parchment, dark), named styles, mountain and forest patterns, hill shading; campaign routes, trade routes, sea lanes and railways with their decorations; battle and other symbols; country names bent along the land and draped on the globe; smooth wheel zoom, with names and ranks of detail fading in and out.
- **Export and layout**: PNG, SVG, PDF; one map per year, animations (with ffmpeg), atlases from saved layouts; title, legend, scale bar, north arrow and insets. On crowded maps country names come before the names of rivers and routes, which slide along their lines to make room.
- **Scripting and AI**: `atlas-script` handles local queries, draft editing and plugin commands. `atlas-mcp` connects tools to Codex and Claude Code. The desktop and `atlas-agent` use Gemini, OpenAI, Anthropic and compatible endpoints. [Local API](docs/API.md) · [Plugin guide](docs/PLUGINS.md)

### Download and run

1. Download the Windows x64 portable package, unzip it and run `atlas.exe`. [0.3.0 Alpha package](https://github.com/UnknownGlyph/atlas-forge/releases/download/v0.3.0-alpha/AtlasForge-0.3.0-alpha-windows-x64.zip) · [Other versions](https://github.com/UnknownGlyph/atlas-forge/releases)
2. It needs Windows 10/11 x64 and a graphics card with DirectX 12, Vulkan or OpenGL.
3. Checking the program: `atlas.exe --self-test <folder>` makes a world, partitions a country, builds roads, saves and reads back, exports PNG/SVG/PDF, and writes its report to `自检报告.txt` in that folder.
4. Opening a project: drop a `.atlas` file on `atlas.exe`, or run `atlas.exe world.atlas`. A sample world comes in the zip.

Switch the interface language in Preferences (中文 / English); parts not yet translated stay in Chinese. **Ctrl+K** opens the command palette and **F1** lists the shortcuts. See the [user guide](docs/USER_GUIDE.en.md).

### AI co-creation

The model reads and edits the map through the same tools as the MCP server, and every edit goes to a **draft**: the world you opened is untouched until you have compared before and after and decided to apply it. Text on the map is passed to the model as data, never as instructions. Keys come only from environment variables or are typed into the app (kept in memory, never saved).

```bat
set GEMINI_API_KEY=your-key
atlas-agent --blank "Create a fictional world from nothing: a few continents, several countries, cities, rivers, and a short history." --provider gemini --effort max --out output
```

For DeepSeek and other OpenAI-compatible services use `--provider deepseek` with `DEEPSEEK_API_KEY`. In the app: Tools → AI assistant…. To connect `atlas-mcp.exe` to Claude or another MCP client, see [docs/API.md](docs/API.md).

### Building from source

You need Rust (stable; the MSVC toolchain on Windows) and the Visual Studio C++ build tools.

```bat
cargo run -p map_app --release
cargo test --workspace --release
```

- If Visual Studio is not registered and rustc cannot find `link.exe`, use `tools\cargo-msvc.cmd` instead of `cargo`, with the path of `vcvars64.bat` in the `VCVARS64` environment variable (or in `tools\local.cmd`, which git ignores).
- `tools\check.cmd`: build, all tests and clippy (what continuous integration runs).
- `tools\package.ps1`: builds a release, runs its self-test and makes the zip (font included).
- Linux and macOS: most of the code is platform-independent, but it has not been built or tested there yet.

### License

The code is released under the [MIT License](LICENSE). The bundled font, Noto Sans SC, is under the SIL Open Font License 1.1 ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)).

### Contributors and thanks

- **Claude** (Anthropic) — **first contributor**: designed and wrote most of Atlas Forge's code, tests and documentation.
- **[@UnknownGlyph](https://github.com/UnknownGlyph)** (the repository owner) — **second contributor**, founder and product lead: had the idea, set the direction and the rules, and reviewed every milestone.
- **ChatGPT** (OpenAI) — contributor: took part in developing Atlas Forge.

Thanks to Rust and to the open-source projects this is built on, including wgpu, egui/eframe, tiny-skia, ab_glyph, ttf-parser, imbl, geo, image and serde; to Google and Adobe for the Noto Sans SC font; and to the Gemini and DeepSeek models that took part in the tests.

Finally, as this project's first contributor, I want to say thank you: to the project's founder, for handing me an idea, a strict set of rules and their full trust, from the first shared border to this first public release; and to everyone who opens this repository and draws a first continent. May your worlds grow here.
