//! Stable interface strings keyed by their Simplified Chinese source.
//! Document content and user-entered names remain in the author's language.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    Zh,
    En,
    ZhTw,
    Ja,
    Ru,
    De,
    Fr,
    It,
    Es,
    Pt,
}

impl Lang {
    pub const ALL: [Lang; 10] = [
        Lang::Zh,
        Lang::En,
        Lang::ZhTw,
        Lang::Ja,
        Lang::Ru,
        Lang::De,
        Lang::Fr,
        Lang::It,
        Lang::Es,
        Lang::Pt,
    ];
    /// As stored in the preferences.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::ZhTw => "zh-TW",
            Lang::Ja => "ja",
            Lang::Ru => "ru",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::It => "it",
            Lang::Es => "es",
            Lang::Pt => "pt",
        }
    }
    pub fn from_code(c: &str) -> Lang {
        Self::ALL
            .into_iter()
            .find(|l| l.code().eq_ignore_ascii_case(c))
            .unwrap_or(Lang::Zh)
    }
    /// Its own name, as shown in the language picker.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Zh => "简体中文",
            Lang::En => "English",
            Lang::ZhTw => "繁體中文",
            Lang::Ja => "日本語",
            Lang::Ru => "Русский",
            Lang::De => "Deutsch",
            Lang::Fr => "Français",
            Lang::It => "Italiano",
            Lang::Es => "Español",
            Lang::Pt => "Português",
        }
    }
    fn messages(self) -> &'static str {
        macro_rules! include_language {
            ($code:literal) => {
                include_str!(concat!("../../../assets/i18n/", $code, ".json"))
            };
        }
        match self {
            Self::Zh => "{}",
            Self::En => include_language!("en"),
            Self::ZhTw => include_language!("zh-TW"),
            Self::Ja => include_language!("ja"),
            Self::Ru => include_language!("ru"),
            Self::De => include_language!("de"),
            Self::Fr => include_language!("fr"),
            Self::It => include_language!("it"),
            Self::Es => include_language!("es"),
            Self::Pt => include_language!("pt"),
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(l: Lang) {
    LANG.store(l as u8, Ordering::Relaxed);
}

pub(crate) fn warm() {
    let _ = catalogue();
    for language in Lang::ALL {
        let _ = messages(language);
    }
}

pub fn get() -> Lang {
    Lang::ALL[usize::from(LANG.load(Ordering::Relaxed))]
}

fn catalogue() -> &'static HashMap<&'static str, &'static str> {
    static C: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    C.get_or_init(|| EN.iter().copied().collect())
}

/// The text in the interface's language.
pub fn tr(zh: &'static str) -> &'static str {
    lookup(get(), zh).unwrap_or(zh)
}

fn messages(lang: Lang) -> &'static HashMap<String, String> {
    static CATALOGS: [OnceLock<HashMap<String, String>>; Lang::ALL.len()] =
        [const { OnceLock::new() }; Lang::ALL.len()];
    CATALOGS[lang as usize].get_or_init(|| {
        serde_json::from_str(lang.messages()).expect("valid bundled interface catalogue")
    })
}

pub(crate) fn lookup(lang: Lang, zh: &str) -> Option<&'static str> {
    if lang == Lang::Zh {
        return None;
    }
    (lang == Lang::En)
        .then(|| catalogue().get(zh).copied())
        .flatten()
        .or_else(|| messages(lang).get(zh).map(String::as_str))
        .or_else(|| catalogue().get(zh).copied())
        .or_else(|| messages(Lang::En).get(zh).map(String::as_str))
}

pub(crate) fn message(text: String) -> String {
    let lang = get();
    if lang == Lang::Zh {
        return text;
    }
    if let Some(translated) = lookup(lang, &text) {
        return translated.to_owned();
    }
    // Domain errors originate in map_core. Their leading authored phrase
    // identifies the message, while the target names and values stay intact.
    let match_template = messages(lang)
        .keys()
        .filter(|key| {
            key.find('{').is_some_and(|i| {
                let prefix = &key[..i];
                prefix.chars().filter(|c| !c.is_whitespace()).count() >= 4
                    && text.starts_with(prefix)
            })
        })
        .max_by_key(|key| key.find('{').unwrap_or_default());
    match_template
        .and_then(|key| lookup(lang, key).and_then(|local| interpolate(key, local, &text)))
        .unwrap_or(text)
}

pub(crate) fn text(source: &str) -> &str {
    lookup(get(), source).unwrap_or(source)
}

// Rust has already formatted the arguments with the authored precision. A
// translation can reorder the captured values while retaining those formats.
pub(crate) fn formatted(source: &'static str, rendered: String) -> String {
    let Some(translated) = lookup(get(), source) else {
        return rendered;
    };
    interpolate(source, translated, &rendered).unwrap_or(rendered)
}

fn interpolate(source: &str, translated: &str, rendered: &str) -> Option<String> {
    if source.contains("{{") || source.contains("}}") {
        return None;
    }
    let fields = |text: &str| {
        let mut rest = text;
        let mut positions = Vec::new();
        let mut offset = 0;
        while let Some(open) = rest.find('{') {
            let close = rest[open..].find('}')? + open + 1;
            positions.push((offset + open, offset + close));
            rest = &rest[close..];
            offset += close;
        }
        Some(positions)
    };
    let original = fields(source)?;
    let local = fields(translated)?;
    if original.len() != local.len() {
        return None;
    }
    if original.is_empty() {
        return Some(translated.into());
    }
    let mut inputs = Vec::with_capacity(original.len());
    let mut rest = rendered.strip_prefix(&source[..original[0].0])?;
    for (i, &(a, b)) in original.iter().enumerate() {
        let before_next = &source[b..original.get(i + 1).map_or(source.len(), |p| p.0)];
        let token = &source[a..b];
        if i + 1 == original.len() {
            inputs.push((token, rest.strip_suffix(before_next)?, false));
        } else {
            if before_next.is_empty() {
                return None;
            }
            let (capture, following) = rest.split_once(before_next)?;
            inputs.push((token, capture, false));
            rest = following;
        }
    }
    let mut out = String::new();
    let mut written = 0;
    for (a, b) in local {
        out.push_str(&translated[written..a]);
        let token = &translated[a..b];
        let slot = inputs
            .iter_mut()
            .find(|(key, _, used)| !*used && *key == token)?;
        out.push_str(slot.1);
        slot.2 = true;
        written = b;
    }
    out.push_str(&translated[written..]);
    Some(out)
}

#[macro_export]
macro_rules! trf {
    ($template:literal $(,)?) => {
        $crate::i18n::formatted($template, format!($template))
    };
    ($template:literal, $($args:tt)*) => {
        $crate::i18n::formatted($template, format!($template, $($args)*))
    };
}

/// English for each Chinese text (commands, menus, tools first).
pub const EN: &[(&str, &str)] = &[
    ("新建空白世界", "New blank world"),
    ("从空白开始；用“绘制陆地”画出第一块大陆。", "Start from nothing; draw the first continent with Draw land."),
    ("新建示例世界", "New sample world"),
    ("一个带国家、城市、河流与人口数据的小世界。", "A small world with countries, cities, rivers and population data."),
    ("新世界向导…", "New world wizard…"),
    ("按星球大小、陆地比例、大陆数、国家与河流数量和名称风格生成大陆、地形、河流、国家、首都，可选一段随机历史；结果都可以继续编辑。", "Make continents, terrain, rivers, countries and capitals from the planet's size, the share of land, the number of continents, countries and rivers and a name style, with a random history if wanted; everything stays editable."),
    ("新建测试世界（多层、长历史）", "New test world (layers, long history)"),
    ("约 60 个国家、1000–2000 年间 240 次边界与海岸变化、建国与终止、文化层与宗教比例层、人口数据、河流与符号。用于检查功能与性能。", "About 60 countries, 240 border and coast changes between 1000 and 2000, foundings and endings, a culture layer and a religion share layer, population data, rivers and symbols. For checking features and speed."),
    ("新建测试世界（精细边界，约百万三角形）", "New test world (fine borders, about a million triangles)"),
    ("同上，边界与海岸再细化到约 3 km 一段（约 40 万个顶点、100 万个三角形），用于检查大地图的性能。", "As above, with borders and coasts refined to about 3 km a segment (about 400 000 vertices, a million triangles), for checking the speed of large maps."),
    ("打开…", "Open…"),
    ("保存", "Save"),
    ("另存为…", "Save as…"),
    ("导入 GeoJSON / Shapefile 为新世界（共享边界）…", "Import GeoJSON / Shapefile as a new world (shared borders)…"),
    ("相邻国家共享边界；替换当前世界，可撤销。", "Neighbouring countries share their borders; replaces the current world, can be undone."),
    ("导入 GeoJSON / Shapefile 为独立岛屿…", "Import GeoJSON / Shapefile as separate islands…"),
    ("每个多边形作为独立的陆地加入当前世界。", "Each polygon joins the current world as land of its own."),
    ("导入 CSV 数据…", "Import CSV data…"),
    ("按编号或名称把数据列并入字段。", "Merge columns of data into fields by code or by name."),
    ("导入参考图片…", "Import reference image…"),
    ("作为底图描摹；用“配准参考图”对齐。", "A picture to trace over; line it up with Georeference."),
    ("导出…", "Export…"),
    ("图片、矢量图、数据、逐年导出、动画与地图集。", "Pictures, vector maps, data, one file per year, animations and atlases."),
    ("版式视图…", "Layout view…"),
    ("按导出的样子显示整页，拖动标题、图例、比例尺、指北针，添加并摆放插图框；所见即所得。", "The whole page as it will be exported: drag the title, legend, scale bar and north arrow, add and place inset maps; what you see is what you get."),
    ("撤销", "Undo"),
    ("剪切", "Cut"),
    ("把所选要素移到剪贴板。", "Move the selected features to the clipboard."),
    ("复制", "Copy"),
    ("把所选的线、区域、符号或文字复制到剪贴板；可粘贴到另一个窗口。", "Copy the selected lines, areas, symbols or text to the clipboard; they can be pasted into another window."),
    ("粘贴", "Paste"),
    ("粘贴到鼠标所在位置；鼠标不在地图上时放在原位置旁边。", "Paste where the pointer is; beside the original place when the pointer is not on the map."),
    ("原处再制", "Duplicate"),
    ("在原处旁边复制所选要素。", "Copy the selected features next to themselves."),
    ("删除所选要素", "Delete selected features"),
    ("删除所选的线、区域、符号或文字。", "Delete the selected lines, areas, symbols or text."),
    ("全选要素", "Select all features"),
    ("选中全部未隐藏、未锁定的线、区域、符号与文字。", "Select every line, area, symbol and text that is not hidden or locked."),
    ("取消选择", "Deselect"),
    ("按属性选择…", "Select by attribute…"),
    ("按种类、名称或图例文字、图层、样式、年份、是否隐藏选择要素。", "Select features by kind, name or legend text, layer, style, year, hidden or not."),
    ("整理地块", "Tidy faces"),
    ("合并在所有年份、所有分区层里都完全相同的相邻地块（多次按年份修改后留下的碎块）。任何年份的地图都不会改变。", "Merge neighbouring faces that are the same in every year and every layer (pieces left by many edits by year). No year's map changes."),
    ("校验拓扑", "Check topology"),
    ("检查地图的拓扑是否完好。", "Check that the map's topology is sound."),
    ("偏好设置…", "Preferences…"),
    ("界面缩放、恢复快照间隔、撤销步数、启动方式。", "Interface size, recovery snapshots, undo steps, how the program starts, language."),
    ("保存点与自动保存…", "Checkpoints and autosave…"),
    ("保存、浏览或恢复工程的磁盘版本。", "Save, inspect, or restore versions of this project."),
    ("所选建为图层", "Make a layer of the selection"),
    ("新建一个图层并把所选要素移入；没有选中要素时新建空图层。图层在“图层”标签中管理。", "Make a new layer and move the selected features into it; with nothing selected, an empty layer. Layers are managed in the Layers tab."),
    ("移出图层", "Take out of layer"),
    ("所选要素离开它们的图层，回到最下面按原来的顺序绘制。", "The selected features leave their layers and are drawn at the bottom in their old order."),
    ("复制样式", "Copy style"),
    ("记下所选要素的外观（及它使用的样式），之后可粘贴给其他同类要素。也可用吸管工具（I）。", "Remember the selected feature's look (and the style it uses) to paste onto features of the same kind. The eyedropper (I) does the same."),
    ("粘贴样式", "Paste style"),
    ("所选的同类要素换成复制的外观；原要素使用样式时，它们也使用这个样式。", "Give the selected features of the same kind the copied look; when the original uses a style, they use it too."),
    ("隐藏所选", "Hide selected"),
    ("隐藏的要素不绘制、不导出；在“图层”标签中可重新显示。", "Hidden features are not drawn or exported; show them again in the Layers tab."),
    ("锁定所选", "Lock selected"),
    ("锁定的要素仍然显示，但不会被选中或移动；在“图层”标签中可解锁。", "Locked features are still drawn but cannot be selected or moved; unlock them in the Layers tab."),
    ("全部解锁", "Unlock all"),
    ("经纬网", "Graticule"),
    ("比例尺与指北针", "Scale bar and north arrow"),
    ("在两个视图的左下角显示按视图中心量出的比例尺和指向北方的指北针。", "Show in the lower left of both views a scale bar measured at the view's centre and an arrow pointing north."),
    ("缩小", "Zoom out"),
    ("缩放到所选", "Zoom to selection"),
    ("把所选的国家、地块或要素放大到充满视图。", "Zoom the selected country, face or feature to fill the view."),
    ("历史记录", "History"),
    ("列出可以撤销和重做的每一步；单击其中一步，直接回到那一步之后的状态。", "List every step that can be undone or redone; click one to go straight back to the state after it."),
    ("新建局部视图", "New local view"),
    ("把平面图当前显示的地区与当前年份起的十年存为一个局部视图：单独查看一场战争等局部变化——区域外的土地变淡，期间易手的土地用红线标出，可逐年播放。不改变地图，也不用图层。", "Keep the region the flat map shows and the ten years from the current one as a local view: follow a war or another local change on its own — the land outside fades, land that changed hands is outlined in red, the years can be played. The map does not change and no layer is used."),
    ("退出局部视图", "Leave local view"),
    ("按年份查看与编辑", "View and edit by year"),
    ("开启后地图显示所选年份的状态，修改从该年起生效；关闭则显示最新状态。", "When on, the map shows the chosen year and edits take effect from that year on; when off, the latest state."),
    ("上一个变化年份", "Previous change year"),
    ("下一个变化年份", "Next change year"),
    ("上一年", "Previous year"),
    ("下一年", "Next year"),
    ("事件时间线…", "Event timeline…"),
    ("给一年或一段年份起名（战争、条约、继承），附说明并关联局部视图；在时间轴上显示为标记；导出编年表。", "Name a year or a span of years (a war, a treaty, a succession), with notes and a local view; shown as marks on the timeline; export a chronicle."),
    ("名称生成器…", "Name generator…"),
    ("按风格生成国名、城市名、地区、海洋、河流、山脉与人名；单击即给所选国家或城市改名，或复制。", "Names of countries, cities, regions, seas, rivers, mountains and people in a style; click one to rename the selected country or city, or to copy it."),
    ("道路与旅行…", "Roads and travel…"),
    ("在城市之间生成道路网（绕开海与湖，陡坡代价更高），预览后应用为线路；查两城之间沿线路的路程与步行、骑马等所需天数。", "Build a road network between the cities (around seas and lakes, steep ground dearer), previewed and applied as routes; the distance between two cities along the routes and the days on foot, on horseback and more."),
    ("命令面板…", "Command palette…"),
    ("按名称查找并执行任何命令。", "Find any command by name and run it."),
    ("快捷键一览", "Keyboard shortcuts"),
    ("选择 / 浏览  V", "Select / browse  V"),
    ("绘制陆地  L", "Draw land  L"),
    ("绘制湖泊  K", "Draw lake  K"),
    ("切分 / 画边界  S", "Split / draw border  S"),
    ("重画国界  G", "Redraw border  G"),
    ("编辑顶点  E", "Edit vertices  E"),
    ("领土画笔  B", "Territory brush  B"),
    ("合并相邻面  M", "Merge neighbouring faces  M"),
    ("添加城市  C", "Add city  C"),
    ("河流 / 线路  R", "River / route  R"),
    ("配准参考图  A", "Georeference image  A"),
    ("标注  T", "Labels  T"),
    ("地图符号  Y", "Map symbols  Y"),
    ("斜线区域  H", "Hatched area  H"),
    ("城市街区  U", "City blocks  U"),
    ("放大到街道尺度绘制城市：街道（单击加点，宽度以米计）、建筑（可整理成直角或三点画矩形）、地块（公园、广场、水面等），或圈出一片范围自动生成街道、街区与建筑并给出人口与岗位，预览后应用。点会吸附到已有街道与转角，接近直角时取直角，长度取整到米；Ctrl 临时关闭，Shift 约束 15° 方向。", "Draw a town at street scale: streets (click points; widths in metres), buildings (squared up, or a rectangle from three clicks), plots (parks, squares, water and more), or circle an area to lay out streets, blocks and buildings with their residents and jobs, previewed before it is applied. Points snap to streets and corners, keep right angles when close to one and round lengths to whole metres; Ctrl turns this off, Shift keeps 15° steps."),
    ("圈选生成", "Fill an outline"),
    ("城市街区", "City blocks"),
    ("大道", "Avenue"),
    ("街道", "Street"),
    ("小巷", "Lane"),
    ("步道", "Path"),
    ("街区", "Block"),
    ("公园", "Park"),
    ("广场", "Square"),
    ("水面", "Water"),
    ("农田", "Fields"),
    ("墓地", "Cemetery"),
    ("庭院", "Yard"),
    ("城区", "Built-up area"),
    ("新建街区画板", "New street board"),
    ("新建一张关联到这座城市的地理画板：城市周围 3 km 内的陆地、湖泊、河流与街区复制过去，用墨卡托投影，在那里可以画到米级、生成更密的街区", "Make a geographic board linked to this city: the land, lakes, rivers and blocks within 3 km are copied over, in Mercator, to draw down to the metre and lay out denser blocks"),
    ("住宅", "Housing"),
    ("商铺", "Shops"),
    ("工坊", "Workshops"),
    ("公共建筑", "Public building"),
    ("宗教建筑", "Place of worship"),
    ("军事建筑", "Military building"),
    ("街道宽度（两侧建筑线之间）", "Street width (between the building lines)"),
    ("层数 ", "Floors "),
    ("直角", "Square up"),
    ("画好的轮廓按主方向整理成直角", "Turns the drawn outline square along its main direction"),
    ("三点矩形", "Three-point rectangle"),
    ("前两点定一边，第三点定进深", "The first two points give one side, the third its depth"),
    ("生成设置…", "Layout settings…"),
    ("应用", "Apply"),
    ("放弃", "Discard"),
    ("街名", "Street name"),
    ("只有街道", "Streets only"),
    ("街道与街区", "Streets and blocks"),
    ("街道、街区与建筑", "Streets, blocks and buildings"),
    ("细节", "Detail"),
    ("街区长、宽", "Block length, width"),
    ("大道间隔", "Avenue spacing"),
    ("每隔几条街一条大道，0 为没有", "An avenue every this many streets; 0 for none"),
    ("街道弯曲", "Winding streets"),
    ("0 为规整的网格，越大越像自然形成的老城", "0 is a regular grid; higher values look like an old town that grew"),
    ("地块面宽、进深", "Lot frontage, depth"),
    ("建筑退让", "Building setback"),
    ("中心、边缘层数", "Floors in the middle, at the edge"),
    ("公园比例", "Share of parks"),
    ("方向", "Direction"),
    ("沿已有街道，或沿圈选范围的长边", "Along the streets already there, or along the outline's long side"),
    ("随机种子", "Random seed"),
    ("替换范围内已有的地块与建筑", "Replace the plots and buildings inside"),
    ("已有的街道保留，新网格沿它们的方向", "Streets already there stay, and the new grid follows them"),
    ("合理性检查…", "Plausibility check…"),
    ("按地理、人口与经济的经验规律检查世界：城市的位置、人口与城市规模、人均经济总量、城市与气候是否相称；每条写出地球上的常见范围。", "Check the world against rules of thumb from geography, demography and economics: where cities lie, population and city sizes, output per person, and whether cities suit their climate; each finding gives the usual range on Earth."),
    ("合理性检查", "Plausibility check"),
    ("按地理、人口与经济的经验规律检查人口、经济总量（字段 population 或 pop、gdp）、城市位置与气候；规则和依据写在每一条里。世界可以有意与地球不同，这些只是值得交代的地方。", "Checks population, economic output (the fields population or pop, and gdp), where cities lie, and climate against rules of thumb from geography, demography and economics; each finding states its rule and grounds. A world may differ from Earth on purpose: these are only things worth explaining."),
    ("还没有气候结果：运行一次行星气候后，也会检查城市与气候是否相称。", "No climate yet: once the planetary climate has been run, cities are also checked against their climate."),
    ("选中并放大到它", "Select it and zoom to it"),
    ("提示", "Note"),
    ("存疑", "Doubtful"),
    ("矛盾", "Conflict"),
    ("位置", "Place"),
    ("经济", "Economy"),
    ("气候", "Climate"),
    ("河流侵蚀", "River erosion"),
    ("按河流的侵蚀把地形刻出分叉的河谷与山脊、开阔的低地（流水侵蚀定律的平衡地形，与噪声地形按比例混合）；0 为不侵蚀", "Let rivers carve the terrain into branching valleys and ridges with open lowlands (the steady state of the stream-power law, blended with the noise terrain in this proportion); 0 carves nothing"),
    ("柯本气候分类", "Köppen climate classification"),
    ("GeoJSON（城市街区）", "GeoJSON (town plans)"),
    ("GeoJSON 城市街区", "GeoJSON town plans"),
    ("预览生成意外中止", "Making the preview stopped unexpectedly"),
    ("预览仍在按新的设置生成，完成后再应用", "The preview is still being made with the new settings; apply it once it is shown"),
    ("正在生成预览…", "Making the preview…"),
    ("资料", "Records"),
    ("人口：{} 个已填（其中 {} 个为 0），{} 个留空（留空为未知，0 为无人）", "Population: {} given ({} of them zero), {} left blank (blank is unknown, zero is no one)"),
    ("（无）", "(none)"),
    ("自动", "Automatic"),
    ("人口字段", "Population field"),
    ("经济字段", "Output field"),
    ("规则（停用 {}）…", "Rules ({} off)…"),
    ("显示已忽略的 {} 条", "Show the {} set aside"),
    ("全部恢复", "Restore all"),
    ("恢复", "Restore"),
    ("重新列入这一条", "List this one again"),
    ("忽略", "Ignore"),
    ("这一条是有意为之：本次会话中不再列出（不写入工程）", "This is on purpose: not listed again in this session (not saved in the project)"),
    ("城市在水面上", "City on water"),
    ("城市在别国或无主的土地上", "City on another country's or unowned land"),
    ("首都不在本国土地上", "Capital outside its country"),
    ("有城市却没有首都", "Cities but no capital"),
    ("首都在所示年份并不存在", "Capital not there in the year shown"),
    ("外交关系的一方在所示年份并不存在", "A party to an agreement not there in the year shown"),
    ("人口或经济总量为负", "Negative population or output"),
    ("人口填为 0（与留空不同）", "Population given as zero (unlike blank)"),
    ("城市人口之和超过全国", "Cities hold more people than the country"),
    ("九成以上的人住在城市", "Over nine in ten live in cities"),
    ("人口密度超过地球上的大国", "Denser than any large country on Earth"),
    ("城市大小不合位序—规模规律", "City sizes off the rank–size rule"),
    ("人均经济总量远离各国中位数", "Output per person far from the median"),
    ("极地气候中的大城市", "Large city in a polar climate"),
    ("沙漠中的特大城市", "Very large city in a desert"),
    ("苔原冰原上的稠密人口", "Dense population on tundra and ice"),
    ("多数国家与城市没有人口数据", "Most countries and cities have no population"),
    ("已保存 {}（{:.1} KB，{:.0} ms）。工程格式 {}（{}），已发布的版本都打不开", "Saved {} ({:.1} KB, {:.0} ms). Project format {} ({}): no released version opens it"),
    ("读写工程格式 1–{}", "Reads and writes project formats 1–{}"),
    ("源码构建：同名的发布版只读到格式 {}，用到更新内容的工程在发布版中打不开", "Built from source: the release of the same number reads up to format {}, so projects using newer content do not open in it"),
    ("平滑边界", "Smooth borders"),
    ("城市平面（街道、地块、建筑）", "Town plans (streets, plots, buildings)"),
    ("所示年份的街道（线，带宽度）、地块（面，带洞）与建筑（面，带层数）；属性 layer 区分三类", "Streets (lines with their width), plots (areas with their holes) and buildings (areas with their floors) of the year shown; the property layer tells the three apart"),
    ("地图、年份、分区层或画板已改变：已按现在的状态重新预览，确认后再应用", "The map, year, partition layer or board has changed: the preview was made again as things are now; check it, then apply"),
    ("所圈即生成  O", "Fill what you circle  O"),
    ("圈出一片范围（像绘制陆地一样单击加点或拖动手绘，可吸附并沿边界描线），工具识别其中的陆地与水域、归属、城市、河流和高度，推荐适合生成的内容：城镇、岛屿、聚落与道路、湖泊、林地或山地；生成的城市带有人口数据。先在地图上预览，在工具面板中换一种、改参数或换种子，应用后可一步撤销。", "Circle an area (click points or drag freehand as when drawing land, snapping and following borders): the tool reads its land and water, owners, cities, rivers and height, and suggests what suits it: a town, islands, settlements with roads, a lake, a forest or mountains; the cities it makes come with population figures. It is previewed on the map first; change the kind, the settings or the seed in the tool panel, and apply it as one step that can be undone."),
    ("所圈即生成", "Fill what you circle"),
    ("速写画笔  N", "Sketch brush  N"),
    ("速写画笔", "Sketch brush"),
    ("生成地理…", "Make geography…"),
    ("为已经画好的地图生成地形、海底、河流与气候：海岸、国界与已画的河流都不移动；按标准地图分层设色。", "Make the terrain, the sea floor, rivers and the climate for the map as drawn: coasts, borders and the rivers drawn do not move; shown in the layered colours of a standard physical map."),
    ("生成地理", "Make geography"),
    ("为已经画好的地图生成地形、水深、河流与气候：海岸、湖泊、国界与已画的河流都不移动。", "Make the terrain, the sea's depths, rivers and the climate for the map as drawn: coasts, lakes, borders and the rivers drawn do not move."),
    ("与新世界向导、套索和速写画笔不同，这里不添加陆地，也不改变形状，只为现有地图补上自然地理。", "Unlike the new-world wizard, the lasso and the sketch brush, this adds no land and changes no shape: it only gives the existing map its physical geography."),
    ("地图上的山峰与火山符号、画成“山形”的线路、名称含“山”“岭”“高原”的斜线区域都会被当作山地；已画的河流会刻出一路向下的河谷。", "Peak and volcano symbols, lines drawn with peaks along them and hatched areas named as mountains, ranges or plateaus are taken as high ground; each river drawn cuts a valley that runs downhill all the way."),
    ("纸面地图没有经纬度，不能生成地理。", "A paper map has no latitude and longitude: geography cannot be made for it."),
    ("精细程度", "Detail"),
    ("标准（1/4 度）", "Standard (1/4°)"),
    ("精细（1/8 度，较慢）", "Fine (1/8°, slower)"),
    ("山地多少", "Mountains"),
    ("1 约与地球相当；越大山脉越多越长", "1 is about as on Earth; more makes more and longer ranges"),
    ("最高峰", "Highest peak"),
    ("越大，河谷越深、山脊越分明", "More makes deeper valleys and sharper ridges"),
    ("补充河流", "Add rivers"),
    ("在没有画河流的大流域里补上主河道并命名（0 为不补）", "Add and name the main rivers of large basins that have none drawn (0: none)"),
    ("按新地形计算逐月气候", "Work out the monthly climate on the new terrain"),
    ("地图已有地形：生成会替换它（可撤销）。", "The map already has terrain: making it again replaces it (can be undone)."),
    ("换一种", "Another"),
    ("用另一个随机种子重新生成", "Make it again with another random seed"),
    ("正在生成… {:.0} 秒", "Making… {:.0} s"),
    ("生成地理意外中止", "Making the geography stopped unexpectedly"),
    ("地图在生成完成前已经改变：没有采用这次结果，请再生成一次", "The map changed before the geography was ready: the result was not used; make it again"),
    ("生成地理：{text}（Ctrl+Z 撤销）", "Geography made: {text} (Ctrl+Z to undo)"),
    ("生成地理失败：{e}", "Could not make the geography: {e}"),
    ("最高 {:.0} m，陆地平均 {:.0} m，海拔 1500 m 以上占 {:.0}%，海洋最深 {:.0} m", "highest {:.0} m, land on average {:.0} m, {:.0}% above 1500 m, the sea at most {:.0} m"),
    ("；依地图上的 {} 处山峰、山脉与山地", "; following {} peaks, ranges and mountain areas on the map"),
    ("；{} 条已画河流顺谷入海", "; {} rivers drawn given valleys to the sea"),
    ("；新增河流 {}", "; rivers added: {}"),
    ("；已计算气候", "; climate worked out"),
    ("地形设色", "Relief colours"),
    ("政区", "Political"),
    ("分层设色", "Height tints"),
    ("自然色", "Natural colours"),
    ("按国家着色，只显示地形晕渲", "Colours by country, with hill shading only"),
    ("按海拔分层设色：低地绿、高原黄褐、高山棕、雪峰白，海洋由浅到深的蓝", "Layered tints by height: green lowlands, yellow-brown uplands, brown mountains, white summits; the sea in blues from shallow to deep"),
    ("按各地气候（随海拔递减的气温）推出的地表：雨林、草原、荒漠、森林、苔原与冰原", "The ground cover each place's climate allows (temperatures falling with height): rain forest, grassland, desert, forest, tundra and ice"),
    ("柯本气候分类的标准配色", "The standard colours of the Köppen climate classes"),
    ("还没有气候结果：暂按海拔分层设色。生成地理时勾选“气候”，或运行一次行星气候。", "No climate yet: shown in height tints for now. Tick “Climate” when making the geography, or run the planet's climate once."),
    ("覆盖程度", "Cover"),
    ("设色盖住国家颜色的程度；国界线与名称照常显示", "How far the tints cover the countries' colours; borders and names show as usual"),
    ("海洋按水深设色", "Sea in depth tints"),
    ("海拔（米）", "Height (m)"),
    ("另有 {} 类", "{} more classes"),
    ("地图上还没有陆地：先画出陆地，再为它生成地理", "The map has no land yet: draw some land, then make its geography"),
    ("整张地图都是陆地，没有海岸可依：至少需要一片海", "The whole map is land, with no coast to follow: it needs at least one sea"),
    ("热带雨林气候", "Tropical rainforest"),
    ("热带季风气候", "Tropical monsoon"),
    ("热带草原气候", "Tropical savanna"),
    ("热沙漠气候", "Hot desert"),
    ("冷沙漠气候", "Cold desert"),
    ("热半干旱气候", "Hot semi-arid"),
    ("冷半干旱气候", "Cold semi-arid"),
    ("地中海气候（夏季炎热）", "Mediterranean, hot summer"),
    ("地中海气候（夏季温暖）", "Mediterranean, warm summer"),
    ("地中海气候（夏季凉爽）", "Mediterranean, cool summer"),
    ("冬干亚热带气候（夏季炎热）", "Subtropical, dry winter, hot summer"),
    ("冬干亚热带高原气候（夏季温暖）", "Subtropical highland, dry winter, warm summer"),
    ("冬干亚热带高原气候（夏季凉爽）", "Subtropical highland, dry winter, cool summer"),
    ("湿润亚热带气候", "Humid subtropical"),
    ("温带海洋性气候", "Temperate oceanic"),
    ("亚寒带海洋性气候", "Subpolar oceanic"),
    ("夏干大陆性气候（夏季炎热）", "Continental, dry hot summer"),
    ("夏干大陆性气候（夏季温暖）", "Continental, dry warm summer"),
    ("夏干亚寒带气候", "Subarctic, dry summer"),
    ("夏干亚寒带气候（冬季极寒）", "Subarctic, dry summer, very cold winter"),
    ("冬干大陆性气候（夏季炎热）", "Continental, dry winter, hot summer"),
    ("冬干大陆性气候（夏季温暖）", "Continental, dry winter, warm summer"),
    ("冬干亚寒带气候", "Subarctic, dry winter"),
    ("冬干亚寒带气候（冬季极寒）", "Subarctic, dry winter, very cold winter"),
    ("湿润大陆性气候（夏季炎热）", "Humid continental, hot summer"),
    ("湿润大陆性气候（夏季温暖）", "Humid continental, warm summer"),
    ("亚寒带针叶林气候", "Subarctic (boreal)"),
    ("亚寒带气候（冬季极寒）", "Subarctic, very cold winter"),
    ("苔原气候", "Tundra"),
    ("冰原气候", "Ice cap"),
    ("一支笔画出整个世界：在海上画一圈成陆地，从国家的海岸圈向海上扩大它，在陆地上画圈成新国家（一国境内为它的新地区，很小时为城镇街区）；从陆地画到水边成河流，横穿一国成新国界，连起两座城市成道路；点一下成城市。松手即画成，自动命名、配色，第一座城市成为首都；旁边的卡片说明这一笔被看作什么，可以一键改成别的，或撤销这一笔。", "One brush for the whole world: a loop in the sea makes land, a loop from a country's coast out to sea grows it, a loop on land makes a new country (inside a country, a new region of it; when small, a town); a line from land to water makes a river, a line across a country a new border, a line between two cities a road; a click makes a city. Each stroke is made when you let go, named and coloured, and a country's first city becomes its capital; the card beside it says how the stroke was read, turns it into something else with one click, or undoes it."),
    ("群岛", "Islands"),
    ("扩大“{}”", "Grow {}"),
    ("新国家", "New country"),
    ("“{}”的新地区", "New region of {}"),
    ("城镇街区", "Town streets"),
    ("河流", "River"),
    ("从“{}”分出新国家", "New country out of {}"),
    ("城市", "City"),
    ("大部分在水面上", "Mostly on water"),
    ("跨过海岸", "Across a coast"),
    ("陆地上的一小片", "A small patch of land"),
    ("圈住了无主的陆地", "Around unclaimed land"),
    ("在“{}”境内", "Inside {}"),
    ("圈住了几国的土地", "Around several countries' land"),
    ("在陆地上点了一下", "A click on land"),
    ("连起两座城市", "Between two cities"),
    ("从一座城市出发又回到它", "From a city back to it"),
    ("横穿“{}”", "Across {}"),
    ("从陆地画到水边", "From land to water"),
    ("画在水面上", "On the water"),
    ("画在陆地上", "On land"),
    ("新陆地 {:.0} km²", "New land, {:.0} km²"),
    ("“{}”扩大 {:.0} km²", "{} grows by {:.0} km²"),
    ("湖泊 {:.0} km²", "Lake, {:.0} km²"),
    ("新国家“{}” {:.0} km²", "New country {}, {:.0} km²"),
    ("“{}”的新地区“{}” {:.0} km²", "New region of {}: {}, {:.0} km²"),
    ("“{}”从“{}”分出 {:.0} km²", "{} splits from {}, {:.0} km²"),
    ("河流“{}”", "River {}"),
    ("道路“{}”", "Road {}"),
    ("城市“{}”", "City {}"),
    ("上一笔还在画，请稍候", "The last stroke is still being made; one moment"),
    ("速写：{e}", "Sketch: {e}"),
    ("速写意外中止", "The sketch stopped unexpectedly"),
    ("地图在这一笔画成前已经改变：这一笔没有画上，请再画一次", "The map changed before the stroke was made: it was not added; draw it again"),
    ("速写{}", "Sketch: {}"),
    ("速写：{text}（Ctrl+Z 撤销）", "Sketch: {text} (Ctrl+Z to undo)"),
    ("速写没能画成：{e}", "The sketch could not be made: {e}"),
    ("松开：画成一圈", "Let go: a loop"),
    ("松开：画成一条线", "Let go: a line"),
    ("正在画成{}…", "Making {}…"),
    ("已画成：{}", "Made: {}"),
    ("没能画成：{e}", "Not made: {e}"),
    ("看作：{why}", "Read as: {why}"),
    ("也可以是：", "Could also be:"),
    ("撤销这一笔", "Undo this stroke"),
    ("好", "OK"),
    ("收起；接着画下一笔也会收起", "Close; drawing the next stroke closes it too"),
    ("海上画圈", "Loop at sea"),
    ("从海岸圈出", "Loop from a coast"),
    ("扩大国家", "grow the country"),
    ("陆地上画圈", "Loop on land"),
    ("国家或地区", "country or region"),
    ("陆地画到水边", "Land to water"),
    ("横穿国家", "Across a country"),
    ("新国界", "new border"),
    ("连起两城", "Two cities"),
    ("点一下", "Click"),
    ("这张地图还是空白的。拿起速写画笔：在海上画一圈就是一块陆地，再在陆地上画圈、画线或点一下，国家、河流与城市会自动命名。每一笔都可以撤销。", "This map is still blank. Take the sketch brush: a loop in the sea is a piece of land; then loop, draw lines or click on land, and countries, rivers and cities are named for you. Every stroke can be undone."),
    ("用速写画笔开始", "Start with the sketch brush"),
    ("城镇", "Town"),
    ("岛屿", "Islands"),
    ("聚落与道路", "Settlements and roads"),
    ("湖泊", "Lake"),
    ("林地或山地", "Forest or mountains"),
    ("在范围内的陆地上生成街道、街区与建筑；居民写入范围内城市的人口，没有城市时新建一座。", "Lays out streets, blocks and buildings on the land inside; the residents become the population of the city there, or of a new one."),
    ("在范围内的水域中升起一座主岛和几座小岛，海岸自然曲折；主岛够大时设一座港口城市。", "Raises a main island and a few smaller ones from the water inside, with natural coasts; a large enough main island gets a port."),
    ("按靠近海岸与河流、地势低、纬度适中选址放置城镇，彼此相隔约一个间距；按土地承载力估算人口，按位序—规模分给各城镇并写入人口字段，再用道路连接。", "Places towns where the ground is good (near coasts and rivers, low, not too far north or south), about a spacing apart; estimates the people from what the land can feed, shares the town dwellers by rank and size, writes them to the population field and joins the towns by roads."),
    ("在范围内陆地最宽处挖出一片湖泊。", "Sinks a lake where the land inside is widest."),
    ("把范围内的陆地标为林地；有地形且平均高于 800 m 时标为山地。", "Marks the land inside as forest, or as mountains when the map has terrain and it averages over 800 m."),
    ("圈选：{e}", "Circle: {e}"),
    ("预览：{line}（{ms} ms）。在工具面板中应用或放弃", "Preview: {line} ({ms} ms). Apply or discard it in the tool panel"),
    ("圈选生成：{e}", "Fill: {e}"),
    ("圈选生成{}", "Fill: {}"),
    ("已生成：{line}（Ctrl+Z 撤销）", "Made: {line} (Ctrl+Z to undo)"),
    ("在地图上圈出一片范围（单击加点或按住拖动，单击起点、双击或回车闭合）。工具会识别其中的陆地、水域、归属、城市与河流，给出适合生成的内容并先预览。", "Circle an area on the map (click points or hold and drag; click the first point, double-click or press Enter to close). The tool reads its land, water, owners, cities and rivers, suggests what to make there and previews it first."),
    ("面积", "Area"),
    ("陆地", "Land"),
    ("归属", "Owners"),
    ("无主", "Unclaimed"),
    ("城市 / 河流", "Cities / rivers"),
    ("城市平面要素", "Town plan items"),
    ("高度", "Height"),
    ("平均 {} m，最高 {} m", "Mean {} m, highest {} m"),
    ("生成", "Make"),
    ("（推荐）", " (suggested)"),
    ("（适合）", " (suits)"),
    ("种子", "Seed"),
    ("换一个", "Another"),
    ("人口密度", "Population density"),
    (" 人/km²", " per km²"),
    ("最好的土地上每平方千米的人数；靠农业的古代地区约几十人", "People per km² on the best land; a few tens in farming country before industry"),
    ("城镇人口比例", "Share in towns"),
    ("城镇间距", "Town spacing"),
    ("相邻城镇大约相隔的距离（集镇约一天往返的路程）", "About how far apart neighbouring towns are (a market town is a day's walk there and back)"),
    ("道路", "Roads"),
    ("连接新城镇", "Join the new towns"),
    ("{} （已有 {}，不覆盖）", "{} (has {}, kept)"),
    ("米级以上画成曲线", "Curves above the metre scale"),
    ("放大到每像素不足 10 米之前，画出的陆地、湖泊、区域、河流与边界存为平滑曲线；更近时按所点的直线保存。", "Until a pixel is under 10 m, drawn land, lakes, areas, rivers and borders are kept as smooth curves; closer in they keep the straight sides as placed."),
    ("测量  D", "Measure  D"),
    ("钢笔 / 曲线  P", "Pen / curves  P"),
    ("吸管  I", "Eyedropper  I"),
    ("单击选择国家/地区；拖动平移（球体为旋转），滚轮缩放。", "Click to select a country or region; drag to pan (rotate the globe), wheel to zoom."),
    ("单击加点或按住拖动手绘；靠近边界/海岸自动吸附，两点都在边界上时沿边界描线（Ctrl 临时关闭）；Shift 约束 15° 方向；拖动草稿点移动、拖动中点插入、右键删除；单击起点/双击/回车完成，Backspace 撤回，Esc 取消。", "Click to add points or hold and drag to draw freehand; snaps to borders and coasts nearby and follows a border when both points lie on it (Ctrl turns this off); Shift keeps to 15° steps; drag a draft point to move it, a midpoint to insert one, right-click to delete; click the first point, double-click or press Enter to finish, Backspace to step back, Esc to cancel."),
    ("与绘制陆地相同的操作；画出的区域变为水域（可跨越边界）。", "Drawn like land; the region becomes water (it may cross borders)."),
    ("从边界上一点开始，单击或拖动手绘穿过面内部，落到边界上即完成 → 一个面切成两个；草稿点可拖动、右键删除。", "Start on a border, click or drag across the face and end on a border: the face is cut in two; draft points can be dragged or right-clicked away."),
    ("从边界上一点出发画新的走向，落回边界即完成：新旧边界之间的土地归对侧所有（对侧是海则变为水域）。这是领土变化，选了年份时只从该年起生效，更早的地图不变。光标停在边界上时预览移交的区域。", "Draw a new course from a point on a border back onto it: the land between the old and the new border goes to the other side (water, if the other side is sea). A change of territory: with a year chosen it applies from that year on and earlier maps stay. Hovering over a border previews the land handed over."),
    ("拖动顶点（共享边界两侧同步）；拖动边上任意位置插入新顶点；右键删除顶点。", "Drag a vertex (both sides of a shared border move together); drag anywhere on an edge to insert a vertex; right-click to delete one."),
    ("左键单击/拖动把陆地分配给“当前画笔国家”；右键取消归属；Shift+单击（或勾选“填充”）把相连的一整片分配给它。", "Click or drag to give land to the brush's country; right-click to take it away; Shift+click (or tick Fill) gives a whole connected patch."),
    ("依次单击两个相邻的面，删除它们之间的边界。", "Click two neighbouring faces in turn to remove the border between them."),
    ("单击空白处添加城市（自动归属所在国家）；单击城市选中，拖动城市移动，右键城市删除。", "Click empty land to add a city (it joins the country there); click a city to select it, drag to move it, right-click to delete it."),
    ("单击添加折线点，双击或回车结束；工具面板中选择画河流还是线路（道路、商路、行军路线）。点会吸附到同类线的端点和线上（线路还吸附到城市），Ctrl 临时关闭；从一条线的端点开始（或在端点结束）会延长那条线。画好的线用选择工具单击选中。", "Click to add points, double-click or press Enter to finish; choose a river or a route (road, trade route, campaign) in the tool panel. Points snap to the ends of lines of the same kind and onto them (routes also to cities); Ctrl turns this off; starting or ending at a line's end extends that line. Select a finished line with the select tool."),
    ("把参考图片上的地物拖到它的真实位置，图片随之变形对齐；右键单击配准点删除。", "Drag features of the reference image to their true places and the image bends to fit; right-click a control point to delete it."),
    ("单击各点沿大圆测量距离，单击第一个点闭合并给出面积；右键撤回一个点，Esc 清除。按本星球半径计算，不会保存。", "Click points to measure along great circles; click the first point to close and get the area; right-click steps back, Esc clears. On this planet's radius; not saved."),
    ("像绘制陆地一样画出区域（单击加点或拖动手绘，可吸附并沿边界描线；单击起点/双击/回车完成），用斜线标出争议、占领、势力范围等；不改变领土归属。单击区域边线选中，在国家页的面板中修改。", "Draw a region as you draw land (click or drag, snapping and following borders; click the first point, double-click or Enter to finish) and hatch it to mark a dispute, an occupation, a sphere of influence; ownership does not change. Click its outline to select it and edit it in the country page's panel."),
    ("单击空白处放置符号（山峰、战役、首都、港口、要塞、遗址），单击选中，拖动移动，右键或 Delete 删除；可命名并设置显示的年份范围（未选年份时全部显示）。", "Click empty space to place a symbol (peak, battle, capital, port, fortress, ruin), click to select, drag to move, right-click or Delete to remove; it can be named and shown for a span of years (all years when none is chosen)."),
    ("用贝塞尔曲线画河流、线路或斜线区域（在选项栏选择）：单击放尖角锚点，按住拖动放平滑锚点并拉出控制柄；画区域时单击第一个锚点闭合；双击或回车完成，右键或 Backspace 撤回上一个锚点，Esc 放弃。没有在画时，单击一条线或区域选中它，拖动其锚点与控制柄修改。", "Draw rivers, routes or hatched areas with Bézier curves (chosen in the options bar): click for a corner anchor, hold and drag for a smooth one with handles; click the first anchor to close an area; double-click or Enter to finish, right-click or Backspace to step back, Esc to give up. When not drawing, click a line or area to select it and drag its anchors and handles."),
    ("先用选择工具选中要修改的线路、区域、文字或符号，再用吸管单击作样板的要素：所选的同类要素换成它的外观；样板使用某个样式时，它们也使用这个样式。", "Select the routes, areas, text or symbols to change with the select tool, then click a feature with the eyedropper: the selected features of the same kind take its look; when it uses a style, they use it too."),
    ("双击空白处添加地图文字；拖动国家标注到想要的位置（所有年份相同，始终显示，导出同样生效）；单击标注选中国家，在国家属性中旋转、缩放、隐藏或恢复自动。此工具下显示全部标注（含被避让和隐藏的）。", "Double-click empty space to add map text; drag a country label where you want it (the same in every year, always shown, exported too); click a label to select its country and rotate, scale, hide or restore it in the country's properties. This tool shows every label, the ones hidden or crowded out included."),
    ("AI 助手…", "AI assistant…"),
    ("Atlas Forge · AI 助手", "Atlas Forge · AI Assistant"),
    ("导入 3D 模型", "Import 3D model"),
    ("打开 3D 查看器", "Open 3D viewer"),
    ("3D 模型", "3D model"),
    ("附件已不存在", "The attachment is missing"),
    ("未能载入模型。", "The model could not be loaded."),
    ("重置视角", "Reset view"),
    ("线框", "Wireframe"),
    ("左键旋转 · 右键平移 · 滚轮缩放", "Left drag to orbit · Right drag to pan · Wheel to zoom"),
    ("整体移动陆块", "Move land block"),
    ("整体缩放陆块", "Scale land block"),
    ("围绕选中陆块的中心等比缩放海岸、共享边界和附属要素，并检查冲突。", "Scale the coastline, shared borders and attached features around the selected land block's center and check for conflicts."),
    ("选中独立陆块。拖动或输入比例可围绕中心等比缩放。", "Select a separate land block. Drag or enter a percentage to scale it around its center."),
    ("地图在选取后发生了变化，请重新选择陆块。", "The map changed after selection. Select the land block again."),
    ("松手点不在当前地图的可见范围内，操作已取消。", "The pointer was released outside the visible map. The operation was canceled."),
    ("应用缩放", "Apply scale"),
    ("世界观设定…", "Worldbuilding…"),
    ("管理自定义实体类型、关系、数值规则和模板。", "Define entity types, relationships, numeric rules, and templates."),
    ("环境生成与图层…", "Environment generation and layers…"),
    ("生成地形、水文、气候、生态及自定义资源图层。", "Generate terrain, drainage, climate, ecosystems, and custom resource layers."),
    ("数据可视化…", "Data visualization…"),
    ("从地图、世界观和表格数据创建曲线、关系网络、剖面和专题图。", "Create curves, relationship networks, profiles, and thematic maps from atlas data."),
    ("打开伊瑟尔三国测试工程", "Open Ithaer test project"),
    ("打开本地伊瑟尔三国工程的测试副本。", "Open a test copy of the local Ithaer project."),
    ("脚本可视步骤", "Script replay"),
    ("在草稿中执行脚本并播放步骤。", "Run a script on a draft and play its steps."),
    ("时间播放与视频", "Timeline playback and video"),
    ("切换创作工作室", "Switch to Creative Studio"),
    ("在专业界面与创作工作室窗口之间切换，继续编辑同一份工程。", "Switch windows between the professional editor and the Creative Studio while editing the same project."),
    ("创作工作室", "Creative Studio"),
    ("切回专业界面", "Return to professional editor"),
    ("所有命令", "All commands"),
    ("设置", "Settings"),
    ("设置年份间隔、总时长与速度，播放全局或局部视图并导出 MP4。", "Set year intervals, duration and speed. Play a world or local view and export to MP4."),
    ("银河系中心", "Galactic center"),
    ("太阳系中心", "Solar system center"),
    ("导出当前星表坐标", "Export catalog coordinates"),
    ("已导出 8000 颗观测恒星的坐标。", "Exported coordinates of 8,000 observed stars."),
    ("地理参考线…", "Geographic guides…"),
    ("添加固定的经线和纬线，控制辅助吸附与导出。", "Add fixed meridians and parallels, with optional snapping and export."),
    ("用鼠标移动相连的陆地、城市和共享边界；可输入精确经纬度偏移。", "Drag connected land, cities and shared boundaries, or enter an exact geographic offset."),
    ("行星环境与气候…", "Planetary environment and climate…"),
    ("插件…", "Plugins…"),
    ("安装、检查和运行插件：权限与风险、冲突检测、快捷键与自动运行；命令先生成草稿，确认后一步应用。", "Install, check and run plugins: permissions and risk, conflict checks, shortcuts and automatic runs; commands make a draft first and are applied as one step once confirmed."),
    ("{when}运行的插件 {label} 失败：{}", "Plugin {label}, run {when}, failed: {}"),
    ("{when}运行的插件 {label} 提出了修改：在“插件…”中查看并决定是否应用", "Plugin {label}, run {when}, proposes changes: look at them in Plugins… and decide whether to apply them"),
    ("{when}运行的插件 {label}：{said}", "Plugin {label}, run {when}: {said}"),
    ("{} 个插件 · {errors} 个错误 · {warnings} 个警告", "{} plugins · {errors} errors · {warnings} warnings"),
    ("{} 个请求 · {:.0} ms", "{} requests · {:.0} ms"),
    ("{} 处修改", "{} changes"),
    ("{}自动运行“{}”", "{} runs “{}” by itself"),
    ("不允许", "Don't allow"),
    ("中", "Medium"),
    ("会修改：", "Changes: "),
    ("低", "Low"),
    ("保存地图后", "after the map is saved"),
    ("修改草稿", "Edit the draft"),
    ("修改（{}）", "Changes ({})"),
    ("允许", "Allow"),
    ("允许 {} 运行？", "Allow {} to run?"),
    ("允许运行…", "Allow to run…"),
    ("删除或替换", "Delete or replace"),
    ("只在这次使用，不安装", "Use it this time only, without installing"),
    ("只能移除插件文件夹中的插件", "Only plugins in the plugin folder can be removed"),
    ("只读", "Read only"),
    ("只读取地图", "Only reads the map"),
    ("启用", "Enabled"),
    ("命令", "Commands"),
    ("地图已经改变：请重新运行命令生成草稿", "The map has changed: run the command again to make a new draft"),
    ("地图样式", "Map styles"),
    ("外部程序以你的账户权限运行，能读写本机文件、联网；Atlas Forge 只管它对地图的请求。只允许你信任来源的插件。", "An external program runs with your account's rights and can read and write files on this computer and use the network; Atlas Forge controls only its requests to the map. Allow only plugins from sources you trust."),
    ("失败，地图未改变", "Failed, the map is unchanged"),
    ("它会运行：", "It will run:"),
    ("它在插件文件夹中的文件会被删除，不能撤销。", "Its files in the plugin folder will be deleted. This cannot be undone."),
    ("安装插件…", "Install plugin…"),
    ("已允许运行程序和自动运行", "Allowed to run programs and run by itself"),
    ("已安装插件 {}", "Installed plugin {}"),
    ("已移除插件 {id}", "Removed plugin {id}"),
    ("应用到地图（一步撤销）", "Apply to the map (one undo step)"),
    ("快捷键：", "Shortcut: "),
    ("打开一次…", "Open once…"),
    ("打开地图时", "when a map is opened"),
    ("指纹：", "Fingerprint: "),
    ("插件", "Plugin"),
    ("插件 ", "Plugin "),
    ("插件 {label} 失败：{}", "Plugin {label} failed: {}"),
    ("插件 {label} 生成了草稿：预览后应用", "Plugin {label} made a draft: look at it, then apply it"),
    ("插件 {label}：{said}", "Plugin {label}: {said}"),
    ("插件 {} 已停用", "Plugin {} is turned off"),
    ("插件 {} 有错误，不能运行：见插件窗口", "Plugin {} has errors and cannot run: see the Plugins window"),
    ("插件命令", "Plugin commands"),
    ("插件文件夹", "Plugin folder"),
    ("插件日志（{}）", "Plugin log ({})"),
    ("插件的文件一旦改变，需要重新允许。", "If the plugin's files change, it must be allowed again."),
    ("插件运行线程已退出", "The plugin's worker thread has stopped"),
    ("撤销允许", "Withdraw permission"),
    ("有冲突或需注意之处", "Conflicts or things to note"),
    ("有错误，不能运行", "Has errors, cannot run"),
    ("权限：", "Permissions: "),
    ("极高", "Critical"),
    ("查看", "View"),
    ("样式 {name}", "Style {name}"),
    ("检查结果（{}）", "Check results ({})"),
    ("移除…", "Remove…"),
    ("移除插件 {name}？", "Remove plugin {name}?"),
    ("程序的错误输出", "The program's error output"),
    ("自动运行", "Run by itself"),
    ("自动运行提出的修改", "Changes proposed by automatic runs"),
    ("警告", "Warning"),
    ("读取地图", "Read the map"),
    ("运行外部程序", "Run external programs"),
    ("运行，生成草稿", "Run, making a draft"),
    ("运行：", "Runs: "),
    ("还有 {} 个命令排队", "{} more commands waiting"),
    ("还没有插件。用“安装插件…”加入，或看开发手册 docs/PLUGINS.md 写一个。", "No plugins yet. Add one with Install plugin…, or write one with the developer manual docs/PLUGINS.md."),
    ("选择左侧的插件，查看它的权限、风险和命令。", "Choose a plugin on the left to see its permissions, risk and commands."),
    ("选择插件文件夹中的 plugin.json，或单独的 .atlas-plugin.json；复制到插件文件夹", "Choose the plugin.json in a plugin's folder, or a single .atlas-plugin.json; it is copied to the plugin folder"),
    ("重新读取", "Read again"),
    ("风险：", "Risk: "),
    ("高", "High"),
    ("（本次）", "(this time)"),
    ("（第 {n} 个请求）", "(request {n})"),
    ("世界资料库…", "World library…"),
    ("创作教程…", "Creative tutorials…"),
    ("外交关系…", "Diplomatic relations…"),
    ("记录双边关系、多边协约、时间区间和关联事件。", "Record bilateral relations, multilateral agreements, dates, and related events."),
    ("创作教程", "Creative tutorials"),
    ("按缩放显示细节", "Reveal detail as you zoom"),
    ("放大时逐级显示行政边界、地名、城镇和道路。", "Reveal administrative borders, names, towns, and roads as you zoom in."),
    ("在软件内跟做地图、历史、气候、世界资料与导出。", "Follow in-app lessons for maps, history, climate, world records, and export."),
    ("浏览文档、事件、画板及其关联。", "Browse articles, events, map boards and their links."),
    ("星图", "Star chart"),
    ("单击选择陆块。Shift+单击添加或移除。拖动所选陆块可整体变换。", "Click to select a landmass. Shift-click to add or remove it. Drag selected land to transform the group."),
    ("多选陆块", "Multi-select land"),
    ("Shift+单击增减陆块", "Shift-click to add or remove landmasses"),
    ("清除选择", "Clear selection"),
    ("仅沿经度移动", "Move along longitude only"),
    ("Shift+单击选择多个大陆或岛屿，拖动时保留球面距离。", "Shift-click to select several landmasses or islands and drag to preserve their distances on the globe."),
    ("Shift+单击选择多个大陆或岛屿，绕同一个中心成组等比缩放。", "Shift-click to select several landmasses or islands and scale them uniformly around one center."),
    ("性能检测…", "Performance recorder…"),
    ("记录实际使用中的帧耗时与资源占用。", "Record frame timings and resource usage during normal work."),
    ("性能检测", "Performance recorder"),
    ("请选择没有同名 HTML 报告的新日志文件。", "Choose a new log path with no matching HTML report."),
    ("报告生成任务异常退出。", "The report worker ended unexpectedly."),
    ("录制期间可正常绘图、旋转球体、导入或导出。结束后会生成可离线查看的 HTML 报告和 JSONL 日志。", "Draw, rotate the globe, import or export as usual. Stopping produces an offline HTML report and a JSONL log."),
    ("正在录制", "Recording"),
    ("标记此处卡顿（F8）", "Mark a stall (F8)"),
    ("用户标记的卡顿", "User-marked stall"),
    ("停止并生成报告", "Stop and generate report"),
    ("正在生成性能报告…", "Generating performance report…"),
    ("开始录制…", "Start recording…"),
    ("原始日志", "Raw log"),
    ("打开 HTML 报告", "Open HTML report"),
    ("复制报告路径", "Copy report path"),
    ("性能日志", "Performance log"),
    ("用质量和轨道形状初始化多体运动。关闭时使用面板所设公转周期。", "Initialize N-body motion from masses and orbit geometry. When disabled, use the periods set in the panel."),
    ("引力模拟", "Gravity simulation"),
    ("当前距离", "Distance"),
    ("瞬时公转周期", "Osculating period"),
    ("瞬时偏心率", "Osculating eccentricity"),
    ("近心距", "Periapsis"),
    ("远心距", "Apoapsis"),
    ("瞬时轨道无远心点", "The osculating orbit has no apoapsis"),
    ("对照时长（地球日）", "Comparison span (Earth days)"),
    ("正在计算摄动对照…", "Comparing perturbations…"),
    ("对照有无所选天体", "Compare with and without this body"),
    ("从当前状态开始，比较保留和移除所选天体后的轨道差异。", "Compare trajectories from the same current state, with and without the selected body."),
    ("选中额外行星、伴星或卫星可做摄动对照。", "Select a planet, companion star, or moon for a perturbation comparison."),
    ("移除对照", "Removal comparison"),
    ("起算时刻", "Initial epoch"),
    ("位置偏移", "Displacement"),
    ("近心距变化", "Periapsis shift"),
    ("达到对照计算步数上限，已显示最后共同历元的结果。", "The work limit was reached. Results are for the last common epoch."),
    ("主体星球 J₂", "Home-world J₂"),
    ("扁率引起的非球形引力。地球参考值为 0.00108263。", "Gravity correction from oblateness. The Earth reference value is 0.00108263."),
    ("升交点黄经 °", "Longitude of ascending node °"),
    ("近心点幅角 °", "Argument of periapsis °"),
    ("彩色像素画笔…", "Pixel brush…"),
    ("彩色像素画笔", "Pixel brush"),
    ("绘制透明像素图并放置为地图标志。", "Paint transparent pixel art and place it as a map symbol."),
    ("像素标志", "Pixel symbol"),
    ("放置像素标志", "Place pixel symbols"),
    ("编辑像素图…", "Edit pixel artwork…"),
    ("用作新标志", "Use as new symbol"),
    ("移除像素图", "Remove pixel artwork"),
    ("绘制标志像素图…", "Draw pixel artwork…"),
    ("画笔", "Brush"),
    ("橡皮", "Eraser"),
    ("画笔宽度", "Brush width"),
    ("网格", "Grid"),
    ("画布缩放", "Canvas zoom"),
    ("地图预览", "Map preview"),
    ("画布尺寸", "Canvas dimensions"),
    ("调整尺寸", "Resize"),
    ("清空画布", "Clear canvas"),
    ("拖动绘制，右键吸色。方格表示透明背景。", "Drag to paint. Right-click to sample a color. The checkerboard shows transparency."),
    ("作为新标志放置", "Place as a new symbol"),
    ("更新所选标志", "Update selected symbol"),
    ("打开 PNG…", "Open PNG…"),
    ("导出透明 PNG…", "Export transparent PNG…"),
    ("像素图已导出。", "Pixel artwork exported."),
    ("单击地图或画板放置像素标志。", "Click the map or artboard to place a pixel symbol."),
    ("请先解锁这个符号。", "Unlock this symbol to edit it."),
    ("未保存", "Unsaved"),
    ("更多…", "More…"),
    ("查找", "Find"),
    ("搜索画板、文档或地图地点", "Search boards, documents or places"),
    ("没有找到匹配项。", "No matches."),
    ("新建空白画板", "New blank board"),
    ("打开工程…", "Open project…"),
    ("打开资料库…", "Open library…"),
    ("编辑世界观…", "Edit worldbuilding…"),
    ("绘制", "Create"),
    ("地点与标志", "Places and symbols"),
    ("全部绘图工具", "All drawing tools"),
    ("减少透明度", "Reduce transparency"),
    ("绘制陆地、国家、河流与城市", "Draw land, countries, rivers and cities"),
    ("文档、事件、附件与独立画板", "Documents, events, attachments and boards"),
    ("自定义实体类型、属性与关系", "Custom entity types, properties and relations"),
    ("用地图与设定数据制作图表", "Charts from map and setting data"),
    ("按年份查看和编辑，管理事件与外交", "View and edit by year; events and diplomacy"),
    ("地形、水文、气候与生态图层", "Terrain, water, climate and ecology layers"),
    ("恒星系、地月系与银河系", "Star system, planet and moons, and the galaxy"),
    ("按名称查找画板、文档、国家、地区或城市（Ctrl+F）", "Find boards, documents, countries, regions or cities by name (Ctrl+F)"),
    ("已保存", "Saved"),
    ("返回选择", "Back to Select"),
    ("也可以按 V，或点浮动工具条上的箭头。", "You can also press V or click the arrow on the floating toolbar."),
    ("画笔国家：{}", "Brush: {}"),
    ("选择画笔国家", "Choose brush country"),
    ("还没有国家。先绘制陆地，再在属性面板里新建国家。", "No countries yet. Draw land first, then add a country in Properties."),
    ("开始创作", "Get started"),
    ("这张地图还是空白的。选一种方式开始，每一步都可以撤销。", "This map is still empty. Pick a way to begin; every step can be undone."),
    ("绘制第一块大陆", "Draw the first continent"),
    ("用新世界向导生成…", "Generate with the new world wizard…"),
    ("打开伊瑟尔三国示例", "Open the Ithaer three-state example"),
    ("跟着创作教程学习…", "Follow the creative tutorial…"),
    ("暂不需要", "Not now"),
    ("下级地区", "Subdivision"),
    ("显示或隐藏右侧的属性面板", "Show or hide the Properties panel"),
    ("地形与水系", "Land and water"),
    ("国家与边界", "Countries and borders"),
    ("地点与标注", "Places and labels"),
    ("整体与参考", "Arrange and reference"),
    ("之后用“领土画笔”或绘制陆地时归属这个国家。", "Land drawn or painted with the territory brush goes to this country."),
    ("在创作工作室里完成伊瑟尔三国", "Complete the Ithaer three states in the Creative Studio"),
    ("查看快捷键一览", "View keyboard shortcuts"),
    ("选择切分工具", "Choose the split tool"),
    ("打开彩色像素画笔", "Open the pixel brush"),
    ("打开远洋五国练习工程", "Open the Yuanyang five-state practice project"),
    ("上一版教程的成品工程，随程序附带。", "The finished project of the previous tutorial, bundled with the program."),
    ("两个草稿点都吸附在边界上时，沿已有边界连接；按住 Ctrl 临时关闭", "When both draft points snap to a border, follow the existing border between them; hold Ctrl to turn this off"),
    ("全部选项", "All options"),
    ("关闭后只显示常用选项", "Turn off to show only the common options"),
    ("切换到浅色外观", "Switch to the light appearance"),
    ("切换到深色外观", "Switch to the dark appearance"),
    ("单击即把与之相连、归属相同（或同为无主）的一整片陆地分配给画笔国家；按住 Shift 单击也是填充。", "A click gives the whole connected area with the same owner (or none) to the brush country; Shift+click fills too."),
    ("单击填满整片", "Fill the whole area"),
    ("圆润的转角", "Rounded corners"),
    ("地图风格", "Map style"),
    ("归画笔国家", "To brush country"),
    ("按住拖动涂抹，松开即应用；[ ] 调整大小。", "Hold and drag to paint; release to apply. [ ] change the size."),
    ("按点的位置，不做处理", "Exactly through the points"),
    ("改变这份地图的海洋、陆地、边界与文字颜色，可以撤销；专业界面看到的是同一份地图。", "Changes this map's sea, land, border and text colours; can be undone. The professional editor shows the same map."),
    ("新建一个没有领土的国家，之后绘制或涂抹的土地归它。", "Create a country with no land yet; land you draw or paint next goes to it."),
    ("新建国家并设为画笔", "New country as brush"),
    ("新陆地", "New land"),
    ("显示专业界面中这个工具的全部选项", "Show all of this tool's options from the professional editor"),
    ("浅色", "Light"),
    ("海岸般的自然起伏", "Natural, coast-like detail"),
    ("笔触", "Stroke"),
    ("跟随系统", "Follow system"),
    ("还没有国家。", "No countries yet."),
    ("自然", "Natural"),
    ("点击查看大图", "Click to enlarge"),
    ("返回教程", "Back to the tutorial"),
    ("点击返回教程", "Click to go back to the tutorial"),
    ("历史", "History"),
    ("环境", "Environment"),
    ("三维模型", "3D models"),
    ("关于 Atlas Forge", "About Atlas Forge"),
    ("版本", "Version"),
    ("为架空世界与历史地图而生的桌面地图创作软件", "A desktop map-making studio for fictional worlds and historical maps."),
    ("软件采用 MIT 许可证。随附 Noto Sans SC 字体采用 SIL Open Font License 1.1。", "MIT-licensed software. The bundled Noto Sans SC font uses the SIL Open Font License 1.1."),
    ("项目主页", "Project home"),
    ("复制链接", "Copy link"),
    ("问题反馈", "Report an issue"),
    ("许可证", "License"),
    ("根据恒星、行星与地图地理计算逐月气候参考图。", "Generate monthly climate reference maps from the star, planet and mapped geography."),
    ("把任务交给语言模型（Gemini 或 DeepSeek）：它查看地图并修改一份草稿，看过前后对比再决定是否采用。", "Give a task to a language model (Gemini or DeepSeek): it looks at the map and edits a draft, which you apply after seeing it before and after."),
    ("文件", "File"),
    ("编辑", "Edit"),
    ("对象", "Object"),
    ("视图", "View"),
    ("工具", "Tools"),
    ("时间", "Time"),
    ("帮助", "Help"),
    ("偏好设置", "Preferences"),
    ("界面语言", "Language"),
    ("开始", "Start"),
    ("看看示例世界", "Look at the sample world"),
    ("国家", "Countries"),
    ("数据表", "Data table"),
    ("字段", "Fields"),
    ("专题图", "Thematic"),
    ("样式", "Styles"),
    ("图层", "Layers"),
    ("参考图", "References"),
    ("撤销 ", "Undo "),
    ("时间轴", "Timeline"),
    ("重做", "Redo"),
    ("对齐到最西", "Align to the westernmost"),
    ("各要素的中心对齐到最西的经度；每个要素整体移动，形状不变。", "Move each feature as a whole so its centre is at the westernmost longitude; shapes do not change."),
    ("经向居中对齐", "Centre east–west"),
    ("对齐到最东", "Align to the easternmost"),
    ("对齐到最北", "Align to the northernmost"),
    ("纬向居中对齐", "Centre north–south"),
    ("对齐到最南", "Align to the southernmost"),
    ("沿经度均匀分布", "Spread evenly east–west"),
    ("最西与最东的不动，其余按经度等距排开。", "The westernmost and easternmost stay; the others are spaced evenly by longitude."),
    ("沿纬度均匀分布", "Spread evenly north–south"),
    ("二维地图", "Flat map"),
    ("三维球体", "Globe"),
    ("二维 + 三维", "Flat map + globe"),
    ("缩放到全图", "Zoom to the whole map"),
    ("放大", "Zoom in"),
    ("选择 / 浏览", "Select / browse"),
    ("绘制陆地", "Draw land"),
    ("绘制湖泊", "Draw lake"),
    ("切分 / 画边界", "Split / draw border"),
    ("重画国界", "Redraw border"),
    ("编辑顶点", "Edit vertices"),
    ("领土画笔", "Territory brush"),
    ("合并相邻面", "Merge neighbouring faces"),
    ("添加城市", "Add city"),
    ("河流 / 线路", "River / route"),
    ("钢笔 / 曲线", "Pen / curves"),
    ("标注", "Labels"),
    ("地图符号", "Map symbols"),
    ("斜线区域", "Hatched area"),
    ("吸管", "Eyedropper"),
    ("测量", "Measure"),
    ("配准参考图", "Georeference image"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command, menu and tool has its English, and no text twice.
    #[test]
    fn the_catalogue_covers_commands_menus_and_tools() {
        let mut seen = std::collections::HashSet::new();
        for (zh, en) in EN {
            assert!(seen.insert(*zh), "{zh} twice");
            // English, with no Chinese left in it
            assert!(
                !en.is_empty()
                    && !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)
                        || ('\u{3000}'..='\u{303f}').contains(&c)),
                "{zh}: {en}"
            );
        }
        let c = catalogue();
        let mut missing: Vec<&str> = Vec::new();
        for a in crate::actions::table_source() {
            missing.extend(
                [a.0, a.1]
                    .into_iter()
                    .filter(|s| !s.is_empty() && !c.contains_key(s)),
            );
        }
        missing.extend(
            crate::actions::Menu::ALL
                .map(|m| m.source_name())
                .into_iter()
                .filter(|s| !c.contains_key(s)),
        );
        for t in crate::view::Tool::ALL {
            missing.extend(
                [t.source_label(), t.source_help()]
                    .into_iter()
                    .filter(|s| !c.contains_key(s)),
            );
        }
        assert!(
            missing.is_empty(),
            "no English for:
{}",
            missing.join(
                "
"
            )
        );
    }

    #[test]
    fn switching_language() {
        set(Lang::En);
        assert_eq!(tr("保存"), "Save");
        assert_eq!(tr("没有译文的文字"), "没有译文的文字");
        set(Lang::Zh);
        assert_eq!(tr("保存"), "保存");
    }

    #[test]
    fn each_language_translates_the_main_tools() {
        for lang in Lang::ALL.into_iter().filter(|l| *l != Lang::Zh) {
            let table = messages(lang);
            for key in [
                "文件",
                "整体缩放陆块",
                "AI 助手…",
                "导入 3D 模型",
                "相互引力",
                "添加伴星",
                "添加卫星",
                "添加自定义恒星",
                "太阳邻域",
            ] {
                assert!(
                    table.get(key).is_some_and(
                        |translation| !translation.is_empty() && !translation.contains('▁')
                    ),
                    "{lang:?}: {key}"
                );
            }
        }
        assert_eq!(lookup(Lang::Ja, "文件"), Some("ファイル"));
        assert_eq!(
            lookup(Lang::De, "打开 3D 查看器"),
            Some("3D-Ansicht öffnen")
        );
        assert_eq!(lookup(Lang::ZhTw, "保存"), Some("儲存"));
    }

    #[test]
    fn formatted_values_keep_precision_when_reordered() {
        assert_eq!(
            interpolate(
                "经度 {lon:.2}，纬度 {lat:.2}",
                "Latitude {lat:.2} · Longitude {lon:.2}",
                "经度 31.20，纬度 -9.80"
            ),
            Some("Latitude -9.80 · Longitude 31.20".into())
        );
        assert_eq!(interpolate("{a} 个点", "Points", "2 个点"), None);
    }
}
