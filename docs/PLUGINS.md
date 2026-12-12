# Atlas Forge 插件开发手册

插件可以给 Atlas Forge 增加命令、快捷键、菜单项、自动运行的钩子和地图样式。
一个插件就是一个文件夹：一份清单 `plugin.json`，加上需要的程序和资料。

本手册适用于清单格式 schema 2、程序协议 protocol 1，从 Atlas Forge 0.3 起。
可以向程序询问它支持的版本：`automation.capabilities` 返回 `plugin_schema` 和 `plugin_protocol`。

- [1. 插件能做什么](#1-插件能做什么)
- [2. 五分钟写一个插件](#2-五分钟写一个插件)
- [3. 安装、启用与允许](#3-安装启用与允许)
- [4. 清单参考](#4-清单参考)
- [5. 声明式命令](#5-声明式命令)
- [6. 外部程序与协议](#6-外部程序与协议)
- [7. 权限](#7-权限)
- [8. 风险等级](#8-风险等级)
- [9. 冲突检测](#9-冲突检测)
- [10. 版本要求](#10-版本要求)
- [11. 快捷键、菜单与命令面板](#11-快捷键菜单与命令面板)
- [12. 钩子：打开与保存时自动运行](#12-钩子打开与保存时自动运行)
- [13. 地图样式](#13-地图样式)
- [14. 调试与测试](#14-调试与测试)
- [15. 打包与发布](#15-打包与发布)
- [16. 安全建议](#16-安全建议)
- [17. 示例与操作一览](#17-示例与操作一览)
- [18. 已知限制](#18-已知限制)

## 1. 插件能做什么

插件通过 Atlas Forge 的自动化接口操作地图。接口提供五十多个操作，每个操作的参数和返回值见 [API.md](API.md)，覆盖：

- **读取**：世界概况、实体与层级、领土与面积、地点查询、要素、图层、历史年份、数据字段、检查报告。
- **修改**：创建、改名、改色、设首都与上级；画陆地、湖泊和领土，划分、割让、吞并、独立和战役；河流、线路、符号、标签、事件；数据字段与表格导入；城市街道、建筑和地块；主题、样式与地形设色。
- **生成**：为已画的地图生成地形、河流与气候（`edit.generate_geography`），或生成一个新世界（`edit.generate_world`）。

插件有两种写法：

| 写法 | 适合 | 能力 |
|---|---|---|
| 声明式命令（`requests`） | 固定的操作序列，用参数替换其中的值 | 只用清单里列出的操作；不需要额外运行任何程序；风险可以从清单里完全看清 |
| 外部程序（`program`） | 需要判断、循环、计算、读取外部资料 | 任意语言写的程序，通过标准输入输出与 Atlas Forge 一问一答；能做任何事 |

无论哪种写法，插件都**只修改草稿**：

- 命令运行在当前地图的一份副本上。用户先看到修改清单，确认后才作为**一步可撤销的操作**应用。
- 命令失败时，草稿整个丢弃，地图不变。
- 插件不能通过接口写文件，也不能保存、覆盖用户的工程（`draft.save` 和 `preview.render` 对插件关闭）。

## 2. 五分钟写一个插件

在任意位置新建文件夹 `hello-river`，放入 `plugin.json`：

```json
{
  "schema": 2,
  "id": "me.hello-river",
  "name": "画一条河",
  "version": "1.0.0",
  "permissions": ["edit"],
  "commands": [
    {
      "id": "draw",
      "label": "在指定位置画一条河",
      "parameters": {
        "name": {"label": "河名", "type": "string", "default": "试验河"},
        "lon":  {"label": "经度", "type": "number", "default": -60},
        "lat":  {"label": "纬度", "type": "number", "default": 10}
      },
      "requests": [
        {"op": "edit.add_river", "args": {"name": {"$param": "name"},
          "points": [[{"$param": "lon"}, {"$param": "lat"}], [-55, 12], [-50, 11]]}}
      ]
    }
  ]
}
```

先在命令行检查并试运行。下面的命令读取示例世界，结果打印为 JSON，不会写任何文件：

```powershell
atlas-script --plugin-check hello-river
```

```powershell
atlas-script --demo --plugin hello-river/plugin.json --command draw --params "{\"name\":\"长河\"}"
```

然后在程序里打开 **工具 › 插件…**，点“安装插件…”，选择这个 `plugin.json`。
插件复制进插件文件夹后，它的命令会出现在：

- 插件窗口；
- **工具 › 插件命令**；
- 命令面板（Ctrl+K），搜索“插件”可以列出全部插件命令。

## 3. 安装、启用与允许

**插件文件夹**位于偏好设置文件旁的 `plugins` 子文件夹。
在 Windows 上是 `%APPDATA%\AtlasForge\plugins`；设置了环境变量 `ATLAS_PREFS` 时，是该文件所在文件夹下的 `plugins`。
Atlas Forge 启动时在后台读取这里的插件：

- 每个含 `plugin.json` 的子文件夹是一个插件；
- 文件夹里单独的 `*.atlas-plugin.json` 也各是一个插件，这种插件只有清单，没有其他文件。

插件窗口提供这些操作：

- **安装插件…**：选择插件文件夹里的 `plugin.json`，整个文件夹会被复制为 `plugins/<id>/`。选择单独的 `.atlas-plugin.json` 时，只复制这一个文件。
  - 同一 id 再次安装会替换旧版本。
  - 文件夹超过 5000 个文件或 512 MB 时拒绝安装，因为 `plugin.json` 应该放在只含插件文件的文件夹里。
- **打开一次…**：只在本次运行中使用，不复制，也不留下记录。
- **启用**复选框：停用的插件，命令、快捷键和钩子都不生效。
- **移除…**：确认后删除它在插件文件夹中的文件：插件自己的文件夹，或单独的清单文件（不能撤销）。
- **允许运行…**：见下文。

**允许（信任）。** 有些插件会运行外部程序（权限 `program`），或在打开、保存地图时自动运行（权限 `hooks`）。这类插件第一次运行前，Atlas Forge 会弹出确认框，列出：

- 风险等级与原因；
- 将要运行的完整命令行；
- 插件的**指纹**：清单和插件文件夹内全部文件的 SHA-256。

用户允许后，指纹会记在偏好设置里。插件的任何文件改变后（例如更新了脚本），指纹不再相符，插件窗口会显示“已改变”。此时程序不会运行，钩子也不会自动运行，直到用户重新允许。
每次运行外部程序前，Atlas Forge 都会重新计算一次指纹，所以允许之后才被替换的文件同样会被拦下。

只用请求、也没有钩子的插件不需要“允许”：它们能做的事已经全部写在清单里，用户在预览草稿时就能看见。

## 4. 清单参考

```json
{
  "schema": 2,
  "id": "作者.插件名",
  "name": "显示名称",
  "version": "1.2.0",
  "description": "一两句说明",
  "author": "作者",
  "homepage": "https://…",
  "atlas": ">=0.3.0, <0.5",
  "requires": {"other.plugin": "^1.0"},
  "conflicts": ["some.plugin"],
  "permissions": ["edit", "delete", "program", "hooks"],
  "commands": [ … ],
  "hooks": [ … ],
  "contributes": {"styles": [ … ]}
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `schema` | 是 | 2；schema 1 的旧清单仍可读取（见下文） |
| `id` | 是 | 唯一标识：ASCII 字母、数字、`.`、`-`、`_`，不超过 128 字符。建议用“作者.名称” |
| `name` | 是 | 显示名称 |
| `version` | 是 | `主.次.修订`，可带 `-beta` 之类的后缀（比较时忽略后缀） |
| `description`、`author`、`homepage` | 否 | 显示在插件窗口 |
| `atlas` | 否 | 支持的 Atlas Forge 版本（[第 10 节](#10-版本要求)）。不符合时插件不能运行 |
| `requires` | 否 | 依赖的插件及其版本要求 |
| `conflicts` | 否 | 不能与之同时启用的插件 id |
| `permissions` | 否 | 见[第 7 节](#7-权限)；只读的插件可以省略 |
| `commands` | 否* | 命令列表 |
| `hooks` | 否 | 自动运行（[第 12 节](#12-钩子打开与保存时自动运行)） |
| `contributes.styles` | 否* | 地图样式（[第 13 节](#13-地图样式)） |

\* 命令和样式至少要有一样。清单不接受未知字段，拼错的字段名会直接报错，不会被静默忽略。

**命令**

| 字段 | 说明 |
|---|---|
| `id` | 命令标识（规则同插件 id），在本插件内唯一 |
| `label` | 显示名称 |
| `description` | 说明 |
| `parameters` | 参数表：`名称 → {"label", "type", "default"}`。`type` 为 `string`、`integer`、`number`、`boolean`、`json` |
| `requests` | 声明式命令的请求列表（与 `program` 二选一） |
| `program` | 外部程序：`{"run": [程序, 参数…], "timeout_s": 120, "max_requests": 100000}` |
| `shortcut` | 快捷键，如 `Ctrl+Alt+K`、`Shift+F5` |
| `menu` | 列在哪里，如 `工具/河流`；不写时用插件名 |

**schema 1。** 0.2 版的旧清单（只有 `commands` 与 `requests`）可以照常安装和运行。
读取时会按它用到的操作推断权限：用了修改操作即视为 `edit`，用了删除或替换类操作即视为 `delete`。

## 5. 声明式命令

`requests` 中每一项是一个请求 `{"op": "...", "args": {...}, "context": {...}}`，与自动化接口的格式相同。`context` 可以指定年份和分区层，见 [API.md](API.md)。
参数值写成 `{"$param": "名称"}`。运行时，整个对象替换为用户填写的值或默认值，并保留原本的类型，例如经度仍然是数字。它可以出现在 `args` 和 `context` 的任何深度。

运行规则：

- 按顺序执行，后面的请求能读到前面的请求已经改出的草稿。全部成功才生成草稿。
- 第 N 个请求失败时，整个草稿回滚，并报告“第 N 个请求”失败的原因。
- `op` 必须是写死的字符串，不能用参数替换。这样插件可能执行的操作在清单里一览无遗，风险评估和权限检查也才可靠。
- 参数在运行前按类型检查，类型不符时不会执行任何请求。

需要条件判断或循环时，改用外部程序。

## 6. 外部程序与协议

```json
"program": {"run": ["python", "-I", "-X", "utf8", "main.py"], "timeout_s": 60}
```

**启动**

- `run[0]` 如果是插件文件夹里的文件，就运行这个文件；否则按命令名在系统 `PATH` 中查找，例如 `python`、`node`、`deno`。
- 工作目录为插件文件夹。
- 环境变量：

| 变量 | 值 |
|---|---|
| `ATLAS_PLUGIN_ID` | 插件 id |
| `ATLAS_PLUGIN_DIR` | 插件文件夹 |
| `ATLAS_VERSION` | Atlas Forge 版本 |
| `ATLAS_PROTOCOL` | 协议版本（1） |
| `PYTHONUNBUFFERED`、`PYTHONIOENCODING` | `1`、`utf-8`，让 Python 立即输出 UTF-8 |

**一问一答（JSON Lines，UTF-8，每行一个 JSON）**

1. Atlas Forge 先向程序的标准输入写一行**问候**：
   ```json
   {"protocol": 1, "atlas": "0.3.0-alpha", "plugin": "me.example", "command": "fill",
    "params": {"suffix": "京"}, "permissions": ["edit", "program"], "world": "示例世界"}
   ```
   `params` 已经填入默认值并通过类型检查。
2. 程序向标准输出写**请求**，每行一个，格式与自动化接口相同：
   ```json
   {"id": 1, "op": "entities.list", "args": {"kind": "country"}}
   ```
   Atlas Forge 在标准输入写回**回答**，每个请求一行，顺序与请求一致：
   ```json
   {"id": 1, "ok": true, "version": "…", "result": {…}}
   {"id": 2, "ok": false, "version": "…", "error": {"kind": "forbidden", "message": "插件没有声明权限 edit"}}
   ```
3. 程序还可以发三种**不需要回答**的消息：
   - `{"op": "plugin.progress", "args": {"message": "第 3/11 个国家", "fraction": 0.27}}`：更新插件窗口的进度条；`fraction` 取 0–1，可以省略。
   - `{"op": "plugin.log", "args": {"message": "…"}}`：写入插件日志，结果里最多保留 2000 行。
   - `{"op": "plugin.done", "args": {"message": "为 11 个国家设了首都", "ok": true}}`：结束。`message` 显示给用户；`"ok": false` 表示失败，此时草稿回滚。

**结束与失败**

- 发出 `plugin.done` 后，程序有 3 秒时间自行退出，之后会被终止。
- 没有发 `plugin.done`、退出码为 0 时，视为成功。
- 非 0 退出码视为失败，标准错误输出的末尾会显示在结果里。
- 以下情况都会终止程序，并且草稿回滚、地图不变：
  - 超过 `timeout_s`（默认 120 秒，最多 3600 秒）；
  - 用户点“取消”；
  - 请求数超过 `max_requests`（默认 100000）；
  - 一行输出超过 64 MB。
- 写到标准输出的不是 JSON 时，Atlas Forge 回答 `{"ok": false, "error": {"kind": "bad_json", …}}`，程序可以继续运行。调试信息请写到标准错误输出，最后 64 KB 会保留下来。

**权限在每个请求上检查**

- 修改类操作需要清单声明 `edit`；删除或替换类操作需要 `delete`（[第 7 节](#7-权限)）。
- 未声明权限时，回答是 `"kind": "forbidden"`。程序可以据此决定是否继续。
- 写文件的操作（`draft.save`、`preview.render`）对插件永远关闭。

**Python 示例**（只用标准库；完整版本见 `docs/examples/plugins/capitals/`）：

```python
import json, sys

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
hello = json.loads(sys.stdin.readline())
params = hello["params"]
_next = 0

def call(op, **args):
    """发一个请求，返回 result；失败时抛出异常。"""
    global _next
    _next += 1
    sys.stdout.write(json.dumps({"id": _next, "op": op, "args": args}, ensure_ascii=False) + "\n")
    sys.stdout.flush()
    reply = json.loads(sys.stdin.readline())
    if not reply.get("ok"):
        raise RuntimeError(reply["error"]["message"])
    return reply["result"]

def tell(op, **args):
    sys.stdout.write(json.dumps({"op": op, "args": args}, ensure_ascii=False) + "\n")
    sys.stdout.flush()

countries = call("entities.list", kind="country")["items"]
for i, c in enumerate(countries):
    tell("plugin.progress", message=c["name"], fraction=i / max(len(countries), 1))
    call("edit.set_color", entity=c["id"], color="#c8b48c")
tell("plugin.done", message=f"给 {len(countries)} 个国家换了颜色")
```

**Node.js 示例**：

```javascript
const rl = require("readline").createInterface({ input: process.stdin });
const lines = rl[Symbol.asyncIterator]();
const next = async () => JSON.parse((await lines.next()).value);
let id = 0;
async function call(op, args = {}) {
  process.stdout.write(JSON.stringify({ id: ++id, op, args }) + "\n");
  const r = await next();
  if (!r.ok) throw new Error(r.error.message);
  return r.result;
}
(async () => {
  const hello = await next();
  const s = await call("world.summary");
  process.stdout.write(JSON.stringify({ op: "plugin.done", args: { message: `${s.name}：${s.counts.entities.country} 个国家` } }) + "\n");
})();
```

## 7. 权限

| 权限 | 含义 | 需要它的情形 |
|---|---|---|
| `read` | 读取地图 | 默认就有，可以不写 |
| `edit` | 修改草稿 | 使用除删除、替换以外的任何 `edit.*` 操作 |
| `delete` | 删除或替换 | `edit.delete`、`edit.remove_urban`、`edit.generate_world`、`edit.generate_geography` |
| `program` | 运行外部程序 | 任何带 `program` 的命令 |
| `hooks` | 自动运行 | 清单里有 `hooks` |

声明式命令的权限在**安装和读取时**检查：用到的操作没有声明对应权限，清单会被拒绝。
外部程序的权限在**每个请求上**检查。权限应当按实际需要声明：多声明的权限会抬高风险等级，用户也会看到。

## 8. 风险等级

插件窗口、允许确认框和 `atlas-script --plugin-check` 都会显示风险等级及其原因。规则如下（取所有原因中最高的一级）：

| 等级 | 原因 |
|---|---|
| **极高** | 运行外部程序。程序以用户账户的权限运行，能读写本机文件、联网，Atlas Forge 无法限制它在地图之外做什么 |
| **高** | 有钩子（自动运行），或者会删除要素、替换整个世界或地形；也包括声明了 `delete` 的外部程序 |
| **中** | 修改地图草稿 |
| **低** | 只读取地图，或只提供样式 |

风险等级只描述插件**能做**什么，不判断插件是否可信。无论哪一级，修改都要经过用户确认才会生效，并且可以一步撤销。

## 9. 冲突检测

每次读取插件、启用或停用插件、允许或撤销允许之后，Atlas Forge 都会把所有插件放在一起检查。
**错误**会阻止相关插件运行；**警告**表示插件能用，但有东西冲突，或者结果可能出人意料。

| 代号 | 级别 | 含义 | 怎么办 |
|---|---|---|---|
| `duplicate_id` | 错误 | 同一个 id 装了不止一份 | 移除多余的一份 |
| `atlas_version` | 错误 | 当前 Atlas Forge 版本不满足 `atlas` 的要求 | 更新 Atlas Forge，或换用匹配的插件版本 |
| `missing_dependency` | 错误 | `requires` 里的插件没有安装 | 安装它 |
| `dependency_version` | 错误 | 依赖已安装，但版本不符合要求 | 更新依赖 |
| `declared_conflict` | 错误 | 与 `conflicts` 中列出的插件同时启用 | 停用其中一个 |
| `disabled_dependency` | 警告 | 依赖的插件被停用了 | 启用它 |
| `shortcut_builtin` | 警告 | 快捷键已被 Atlas Forge 自己使用 | 内置命令优先，插件的这个快捷键不生效；请在清单里换一个 |
| `shortcut_clash` | 警告 | 两个插件用了同一个快捷键 | 双方的这个快捷键都不生效，避免误触发；改掉其中一个 |
| `menu_clash` | 警告 | 两个命令在同一菜单位置同名 | 改名或换位置 |
| `style_clash` | 警告 | 两个插件提供了同名样式 | 改名 |
| `hook_overlap` | 警告 | 同一事件的多个钩子会修改地图的同一部分（领土、实体、样式……） | 它们各自生成草稿、分别确认；后应用的那个基于已经改变的地图，需要重新运行 |
| `untrusted` | 提示 | 插件需要允许才能运行程序或自动运行 | 在插件窗口中允许 |
| `changed` | 警告 | 允许之后，插件的文件改变了 | 确认改动可信后重新允许 |

同样的检查可以在命令行运行：`atlas-script --plugin-check 文件夹…`（[第 14 节](#14-调试与测试)）。

## 10. 版本要求

`atlas` 和 `requires` 的值由比较式组成，比较式之间用逗号分隔，表示须**同时满足**：

| 写法 | 含义 |
|---|---|
| `>=1.2`、`>1.2`、`<=1.2`、`<2` | 比较 |
| `=1.2.3` 或 `1.2.3` | 等于 |
| `^1.2` | 主版本相同且不低于 1.2；主版本为 0 时，次版本也须相同 |
| `~1.2` | 主、次版本都相同 |
| `*` | 任意 |

版本中缺少的部分按 0 计；`-alpha` 之类的后缀在比较时忽略。

## 11. 快捷键、菜单与命令面板

- **快捷键**写成 `Ctrl+Alt+K` 的形式，修饰键可以是 `Ctrl`（Mac 上即 Cmd）、`Alt`、`Shift`；键名用字母、数字、`F1`–`F20` 或 `Delete`、`Enter`、`Space` 等键名。
  - 与 Atlas Forge 自带快捷键冲突，或多个插件用了同一个快捷键时，该快捷键不生效（[第 9 节](#9-冲突检测)）。
  - 不带 Ctrl 或 Alt 的快捷键在文字输入框中不生效。
  - 尽量用 `Ctrl+Alt+字母`：它最不容易与 Atlas Forge 自己的快捷键冲突。
- **菜单**：插件命令列在 **工具 › 插件命令** 中，按 `menu` 指定的位置分组。
- **命令面板**（Ctrl+K）：所有插件命令都显示为“插件 › 位置 › 名称”，可以搜索。
- **参数**：从快捷键、菜单或命令面板运行时，参数全部取默认值。有参数没有默认值时，会打开插件窗口，让用户填写。

## 12. 钩子：打开与保存时自动运行

```json
"permissions": ["hooks"],
"hooks": [{"event": "save", "command": "check"}]
```

| 事件 | 时机 |
|---|---|
| `open` | 打开工程文件或新建地图之后 |
| `save` | 地图成功保存之后 |

钩子的规则：

- 钩子运行的命令，所有参数都要有默认值。
- 插件需要声明 `hooks` 权限，并经过用户**允许**（[第 3 节](#3-安装启用与允许)）。未允许、文件已改变或插件已停用时，钩子不运行。
- 钩子同样在草稿上运行，**不会自行修改地图**：
  - 只读的结果（例如检查报告）显示在状态栏，详细内容在插件窗口；
  - 有修改时，插件窗口的“自动运行提出的修改”中会出现一条提议，用户可以查看、应用或放弃。
- 多个钩子排队依次运行，不会同时修改同一张地图。

## 13. 地图样式

```json
"contributes": {"styles": [
  {"id": "night", "name": "夜色", "style": {"ocean": [18, 26, 40, 255], "coast": [120, 160, 200, 255], "relief": {"mode": "none"}}}
]}
```

`style` 是**部分样式**，与 `edit.set_style` 的参数相同：

- 只修改写出的字段，其余保持不变；
- 嵌套对象（如 `relief`）按字段合并；
- 字段名写错或类型不符时报错，错误信息会列出可用的字段。

在插件窗口点“应用”，样式就作为一步可撤销的操作设到地图上。

常用字段：

| 字段 | 内容 |
|---|---|
| `ocean`、`land`、`lake` | 海洋、陆地、湖泊颜色（RGBA） |
| `coast`、`coast_width` | 海岸线颜色与宽度 |
| `border`、`border_width`、`internal`、`internal_width` | 国界、内部界线 |
| `river`、`river_width`、`label`、`label_bold` | 河流、文字 |
| `tone`、`tone_mix` | 整体色调与混合比例 |
| `coast_glow`、`coast_glow_width` | 海岸晕线 |
| `hillshade` | 山体阴影强度（0–1） |
| `relief` | `{"mode": "none" / "hypsometric" / "natural" / "climate", "opacity": 0–1, "sea": true}` |
| `show_labels`、`show_cities` | 是否显示 |

完整的字段列表可以通过 `edit.set_style` 获得：它的返回值是修改后的完整样式。

## 14. 调试与测试

`atlas-script` 是随程序附带的命令行工具。它不打开窗口，结果和错误都以 JSON 打印到标准输出。

```powershell
atlas-script --plugin-check 插件文件夹或清单…
```

- 可以给多个路径：一个插件的文件夹、装有多个插件的文件夹，或者单个清单。
- 输出每个插件的 id、版本、指纹、权限、风险及原因、命令（含会修改的部分）、钩子与样式，以及读取失败的文件和全部检查结果（`findings`）。
- 有错误时退出码为 1，可以直接用在 CI 中。

```powershell
atlas-script --demo --plugin 插件/plugin.json --command 命令 --params "{…}"
```

- `--demo` 使用示例世界，也可以换成 `--blank`、`--test-world` 或一个 `.atlas` 文件。
- `--params-file 文件` 从文件读取参数。
- `--out 新文件.atlas` 在成功时把结果另存为新文件。原文件不会被改动。
- 运行外部程序的命令必须加 `--allow-program yes`，否则会报错，并显示程序命令行和插件指纹。
- 输出 `ok`、`message`、`log`、`requests`、`results`、`failed_at`、`stderr`、`ms` 和 `changes`（修改清单）。进度消息以 JSON 打印到标准错误输出。

单独调试程序时，可以手动给它输入：把一行问候、再把每个请求的回答依次写进它的标准输入。也可以写一个测试，用 `map_api::plugin::run` 在内存中运行插件（见仓库中的 `crates/map_api/tests/plugins.rs`）。

## 15. 打包与发布

```
my-plugin/
  plugin.json
  main.py
  data/…
```

- 把整个文件夹打成 zip 发布。用户解压后，用“安装插件…”选择其中的 `plugin.json`。
- 只有请求的插件可以只发一个 `名称.atlas-plugin.json` 文件。
- 文件夹中只放插件本身需要的文件：上限为 5000 个文件、512 MB。指纹覆盖全部文件，任何文件变化都需要用户重新允许。
- 不要在插件里放密钥或个人资料。需要密钥时，让用户通过环境变量提供，程序运行时从环境中读取。
- 在说明中写清楚插件需要的运行环境（例如“需要 Python 3.9+，只用标准库”）。
- 每次发布都更新 `version`，并在 `atlas` 中写明测试过的 Atlas Forge 版本范围。

## 16. 安全建议

**给用户**

- 只允许来源可信的插件运行程序。风险等级为“极高”的插件可以做你自己的账户能做的任何事。
- 允许之前，看一眼确认框中的命令行，必要时也看看程序本身。
- 插件改变后（状态显示“已改变”），先弄清改了什么，再重新允许。
- 插件的修改都先以草稿呈现：应用前看清修改清单；应用后仍可一步撤销。

**给作者**

- 只声明需要的权限；能写成声明式命令的，就不要用外部程序。
- Python 用 `-I`（隔离模式）启动，不加载当前目录和用户环境中的模块；用 `-X utf8` 统一编码。
- 不要执行从地图内容中读到的文本（名称、注记等），把它们一律当作数据。
- 访问网络或读写本机文件时，在说明和日志中写清楚做了什么。
- 对每个请求的回答检查 `ok`，失败时用 `plugin.done` 带 `"ok": false` 结束，让草稿回滚，不要留下半成品。

## 17. 示例与操作一览

仓库里的示例在 `docs/examples/`，便携包里在 `示例\` 与 `示例\插件\`：

| 示例 | 写法 | 演示 |
|---|---|---|
| `plugins/capitals/` | Python 外部程序 | 给没有首都的国家设首都：有城市的取第一座，没有的在境内新建一座；参数、进度、日志、快捷键与菜单位置 |
| `plugins/physical-map/` | 声明式 | 为地图生成地形、河流与气候并换用地形图样式；两种地图样式 |
| `plugins/save-check/` | 声明式＋钩子 | 每次保存后运行合理性检查 |
| `create-city.atlas-plugin.json` | schema 1 单文件 | 旧格式仍可使用 |

全部操作及其参数见 [API.md](API.md)。程序运行时也可以发 `automation.capabilities` 请求，取得当前版本支持的全部操作（`tools`，含参数的 JSON Schema）。

## 18. 已知限制

- 外部程序不在沙箱中运行，Atlas Forge 只能限制它对地图的请求。
- 插件不能增加新的绘图工具、面板或自定义绘制。它能使用的界面只有命令、参数表单、进度、日志、草稿预览和样式。
- 钩子目前只有 `open` 和 `save` 两个事件。
- 参数表单只支持五种类型，没有下拉选项、文件选择或取色器。需要时可以用 `string`、`json` 类型代替。
- 风险说明、冲突说明和插件自己的文字目前只有中文；界面的固定文字有英文。
