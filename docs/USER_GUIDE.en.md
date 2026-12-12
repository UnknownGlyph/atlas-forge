# Atlas Forge user guide

Atlas Forge is a desktop program for drawing fictional worlds and historical maps: land and countries on one map whose borders, coasts and ownership change year by year, exported as finished maps. This guide covers the usual ways of working. Every command is also described in the program: press **Ctrl+K** (command palette) or **F1** (shortcuts).

The interface language is set in Preferences (中文 / English); parts of the interface not yet translated stay in Chinese.

The [illustrated creation course](tutorial/README.md) includes the editable five-country example, project data, and 22 lessons.

## 1. Installing and starting

- Unzip `AtlasForge-<version>-windows-x64.zip` and run `atlas.exe`; nothing is installed.
- A graphics card with DirectX 12, Vulkan or OpenGL is needed. If the program cannot start it says so: update the graphics driver; remote desktops and virtual machines may lack a usable device; or set the environment variable `WGPU_BACKEND=dx12` (or `vulkan`, `gl`) and start again.
- The default font of the interface and the exports is the bundled Noto Sans SC (the `fonts` folder, SIL Open Font License); without that folder a Chinese system font is used (Microsoft YaHei, SimHei, …). Names on the map can also use any font installed on the system.
- Checking the program: `atlas.exe --self-test <folder>` makes a world, partitions a country, builds roads, saves and reads back, exports PNG/SVG/PDF, and writes its report to `自检报告.txt` in that folder.
- Opening a project: drop the `.atlas` file on `atlas.exe`, or run `atlas.exe world.atlas`.

## 2. The window

- **Tools (left)**: select, draw land, expand, take, carve lakes, assign, split, lines and rivers, labels, symbols, measure, …
- **Options bar (top)**: the current tool's options.
- **Centre**: the flat map and the globe (View menu to show one). The wheel zooms smoothly about the point under the cursor, as a trackpad scroll or pinch does; hold Space and drag to pan in any tool. `Home` or `Ctrl+0` flies back to the whole map and "Zoom to selection" flies to what is selected (dragging the map stops a flight). Each rank of detail comes in when its units are large enough to tell apart; names fade in and out, and a name on the map keeps its place instead of jumping about. Province borders grow stronger as you zoom in, so they always stand out from the lesser ones; country and province names give way once they are much larger than the view, and the lower right corner then says which country, province and district the middle of the view is in. A capital is a red star, a province seat a double ring, lesser seats a full or an open dot; towns that would overlap wait until there is room.
- **Panels (right)**: countries, data table, fields, thematic maps, styles, layers, reference images; the selection's properties.
- **Timeline (bottom)**: when on, the map shows the chosen year and edits take effect from that year on; when off, the latest state.

## 3. Starting from nothing: the new-world wizard

File → New world wizard…: planet radius, land share, continents, roughness, river erosion, number of countries, name style, rivers, capitals, an optional random history, and a seed (the same seed gives the same world). River erosion carves the noise terrain into branching valleys, ridges and open lowlands by the stream-power law; 0 carves nothing, the default is 0.75. Everything generated stays editable.

## 4. Drawing

- **Sketch brush (N)**: one brush for the whole world, with no tool or brush country to choose first. Drag a stroke and let go, or click; the stroke is read from where it lies and made at once, named in the local name style and coloured apart from its neighbours. A loop in the sea makes land with a natural coast; a loop from a country's coast out to sea grows it; a loop around unclaimed land or several countries makes a new country of the land in it (the sea stays sea); a loop inside a country makes a new region of it (a town when small); a line from land to water makes a river; a line across a country, its ends outside it, makes a new border, the smaller side becoming a new country; a line between two cities makes a road; a click on land makes a city, a country's first city becoming its capital. A stroke that ends near its start is a loop; while drawing, a hint by the pointer says which. The card beside the result says what it became, why, and what else the stroke could be (a lake, forest or mountains, settlements, a region…); one click turns it into that, still one undo step, and *Undo this stroke* or Ctrl+Z takes it back. Strokes are made in the background; one that comes back after the map, year or layer changed is not added. It is on the studio's floating shelf, in its drawing menu and on the blank map's start card; scripts and AI use `edit.sketch`.
- **Draw land / carve water**, **expand** (unclaimed land and sea only) or **take** (neighbours' land too) for the selected country, **assign** a face, **fill bucket**, **split** and **merge**.
- Snapping to edges, nodes and guides while drawing (hold Ctrl to turn it off for a moment).
- Undo / redo with Ctrl+Z / Ctrl+Y; the History panel jumps to any step.
- Land, lakes, hatched areas, rivers and split lines drawn farther out than 10 m a pixel are kept as smooth curves; drawn closer in, they keep the straight sides as placed ("Curves above the metre scale" in the options bar). The flat map zooms to about 3 cm a pixel, the globe to under a metre above the ground.
- **City blocks (U)**, at street scale: streets with widths in metres, buildings (squared up, or a rectangle from three clicks), plots (parks, squares, water and more), or *Fill an outline*: circle an area to lay out a street grid, blocks, lots and buildings, previewed before it is applied, with the residents and jobs the floor area holds. Points snap to streets and corners, keep right angles and round lengths to whole metres. On a world's main map one fill makes at most about 40,000 items; *New street board* in a city's properties copies the land, water and blocks within 3 km onto a linked board in Mercator, where a fill may make 200,000. Fills are made in the background and applied only as shown; a fill made for another board, year or layer is made again. Taking city items away in a year ends those that stood before it, so earlier years keep them; moving land carries the blocks wholly on it. PNG, SVG and PDF exports draw the blocks of the year shown (plots, streets at their width, buildings) over the land and under borders and rivers, and *GeoJSON (town plans)* writes streets, plots with their holes and buildings to one file, told apart by the property `layer`. Projects with town plans use format 13, which needs 0.3.0 or later; 0.2.5 and earlier cannot open them.
- **Fill what you circle (O)**: circle an area and the tool reads what is in it (land and water, owners, cities, rivers, town plans, height) and suggests what suits it: a town on the land, islands in the water (a port on a large main island), settlements placed where the ground is good (near coasts and rivers, low, away from the outline's edge) a spacing apart, peopled from what the land can feed and shared by rank and size, written to the population field and joined by roads, a lake, or a forest or mountains. The result is previewed on the map with its figures and assumptions; it is applied as one step that Ctrl+Z takes back.

## 5. Years and history

- Turn the timeline on (Ctrl+T) and pick a year before editing: the change applies from that year on; earlier years stay as they were.
- Countries have founding and ending years and successors; parents (a province under a country) can change by year too.
- **Events** (Time → Event timeline…), **local views** (a region and a span of years, played back), **custom calendars** (how years are shown).

## 6. Countries, regions and names

- **Automatic partition**: select a country → "自动划分…" in its properties: into new countries or into its provinces, about equal in area, along rivers and ridges where possible; previewed, applied as one undo step. Lakes and enclaves inside are left alone.
- **Name generator** (Tools → Name generator…) and the "random" button by a name; **name styles** per unit, lent by a culture to the places it covers; **automatic colours** (neighbours differ).

## 7. Layers and data

Culture or religion layers beside the political one; share layers split a face between units by percentage. Data fields (population, …) change by year and drive thematic maps. CSV, GeoJSON and Shapefile import and export. **Tools → Plausibility check…** lists, worst first, what is hard to believe in the selected year: cities in the water or on another country's land, cities holding more people than their country, densities beyond any large country on Earth, city sizes far from the rank–size rule, output per person far from the median, and, once a climate has been run, large cities in polar cold or desert. Population is read from the field `population` (or `pop`), output from `gdp`, or from other number fields chosen in the window. A blank population is unknown and skipped; zero means no one lives there, and a country given as zero whose cities have people is a conflict, as is a capital or a party to an agreement not there in the year shown. Whole rules can be switched off, and single findings set aside for the session (not saved). Clicking a finding selects and zooms to its country or city. The findings themselves are written in Chinese.

## 8. Routes, roads and travel

- Routes: campaigns, trade routes, sea lanes, railways; arrows, dashes, broad arrows, decorations (front teeth, railway ticks, peaks, trees).
- **Road network** (Tools → Roads and travel…): roads between the cities around seas and lakes, steep ground dearer; previewed, applied as routes.
- **Travel**: from one city to another along the routes, with the days on foot, by caravan, on horseback and by relay horses; the measuring tool and a selected route show days too.

## 9. Look

Map themes (modern, classic atlas, parchment, dark), named styles and swatches, area patterns (stripes, cross, dots, mountains, forest), hill shading from terrain, country names bent along the land and draped on the globe.

## 10. Export and layout

- File → Export… (Ctrl+E): PNG, SVG, PDF, GeoJSON, Shapefile, CSV; one file per year, animations (with ffmpeg), atlases from saved layouts.
- **Layout view** (File → Layout view…): the page exactly as exported; drag the title, legend, scale bar and north arrow; add inset maps, move them, resize them by their corner. Positions are kept with the export settings and saved layouts.

## 11. Saving and recovery

Projects are `.atlas` files. Each save keeps the file it replaces as `.atlas.bak1` (older ones `.bak2`, `.bak3`). After a crash the next start offers to recover unsaved work.

## 12. Interfaces for scripts and AI

`atlas-query.exe` queries a project from the command line (JSON); `atlas-mcp.exe` is an MCP server for AI clients. The in-app AI panel (when configured) works on a draft that is previewed before it is applied.

**Plugins** (Tools → Plugins…) add commands, shortcuts, menu entries, map styles and commands that run by themselves when a map is opened or saved.

- **Installing.** *Install plugin…* copies a plugin into the plugin folder beside the preferences. *Open once…* uses one for this session only.
- **Risk and conflicts.** Each plugin shows its risk (low, medium, high, critical) with the reasons, its permissions and a fingerprint of its files. Plugins are checked against each other and the program: duplicates, versions, missing dependencies, declared conflicts, shortcuts or menu entries used twice, and automatic runs that change the same part of the map.
- **Permission.** A plugin that runs an external program, or runs by itself, must first be allowed. It must be allowed again whenever its files change.
- **Drafts.** Commands make a draft in the background, with progress and a Cancel button. Nothing changes until *Apply to the map*, which is one undo step. Changes proposed by automatic runs wait in the window for a decision.
- **Command line.** `atlas-script --plugin-check` runs the same checks, and `atlas-script --plugin … --command …` runs a command.

The developer manual (in Chinese) is [PLUGINS.md](PLUGINS.md).

## 13. Planetary environment and climate

**Tools → Make geography…** (also on the studio's Environment page, in the Style panel and the command palette) gives a map that is already drawn its physical geography, without adding land or moving any shape: heights for the land (continents rising inland, mountain belts inside some open-ocean coasts and in the interior, peaks on small islands, then carved into branching valleys by river erosion), the sea floor (shelf, slope, abyssal plain, trenches and mid-ocean ridges), optionally the main rivers of large basins that have none drawn, and the climate on the new ground. Peak and volcano symbols, lines drawn with peaks along them and hatched areas named as mountains or plateaus become high ground; each river drawn gets a valley running downhill to the sea. It runs in the background and lands as one undoable step. **Relief colours** show the result as on a standard physical map: height tints (green lowlands to white summits, the sea in blues by depth), natural colours (ground cover from each place's climate at its own height) or Köppen climate classes, with a key in the map's corner and in PNG, SVG and PDF exports.

Open **Tools → Planetary environment and climate…**, then select **运行模拟** to calculate one reference or **实时更新** to update it as the geography changes. The climate panel uses Chinese labels. It includes month and season selectors, a point inspector, editable and lockable fields, saved scenarios and PNG/CSV export. Visible climate overlays are included in map exports. Layers include the Köppen–Geiger classification (30 classes). Temperatures come from a seasonal energy balance in which land warms and cools faster than the sea, and rain from a water-vapour budget, so a world without open water gets no rain. The physical grid has 96 × 48 cells (3.75 degrees). Projects with climate data require a reader supporting file format 2. [Climate guide in Chinese](CLIMATE.md)

### Pixel brush

Open **Tools → Pixel brush…**, paint on the transparent grid, and choose **Place as a new symbol**. Click on the map or artboard to place the artwork. Right-click the grid to sample a color. Existing pixel symbols can be edited or reused via the symbol panel.

Canvases default to 32 × 32 and accept 1–128 pixels per side. PNG files retain transparency and native resolution. Placed artwork is stored in the project (format 11).
