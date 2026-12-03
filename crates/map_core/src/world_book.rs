//! A flat project graph. IDs are project-local and stable. The active map
//! lives in Document; all other boards contain complete ordinary documents.
//!
//! A project holds several boards (maps), articles, media assets, named
//! places and links between any of these and the objects on a map
//! (countries, faces, borders, events, drawn features), plus the world-view
//! catalogue ([`crate::worldview`]). Switching boards swaps the documents:
//! the board being left is stored in the book, the one opened becomes the
//! working [`Document`], which carries the book. The copy that is saved is
//! switched to the root board, so a file always opens on it.
//!
//! Objects on a map are named by [`Node`]s with stable ids; when the face
//! or border of a node is gone, the anchor point kept for it may find the
//! one now in its place ([`WorldBook::resolve`]).
use crate::doc::{Document, EntityId, LineId};
use crate::features::FeatureRef;
use crate::geom::LonLat;
use crate::topo::{EdgeId, FaceId};
use crate::underlay::Blob;
use imbl::OrdMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// Identifier of a board, article, asset, place or link (one counter).
pub type BookId = u64;
/// The top-level map: always present, never removed.
pub const ROOT: BookId = 0;

/// Anything a link can join: a board, article or asset of the book, a
/// world-view record, or an object on a board (event, entity, face, edge,
/// drawn feature by kind and id, named place).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Node {
    Map(BookId),
    Article(BookId),
    Asset(BookId),
    Event(BookId, u32),
    Entity(BookId, u64),
    Face(BookId, u64),
    Edge(BookId, u64),
    Feature(BookId, u8, u64),
    Place(BookId, BookId),
    Record(crate::worldview::Id),
}

impl Node {
    /// The board the node is on (none for articles, assets and records).
    pub fn board(self) -> Option<BookId> {
        match self {
            Self::Map(id)
            | Self::Event(id, _)
            | Self::Entity(id, _)
            | Self::Face(id, _)
            | Self::Edge(id, _)
            | Self::Feature(id, _, _)
            | Self::Place(id, _) => Some(id),
            Self::Article(_) | Self::Asset(_) | Self::Record(_) => None,
        }
    }
    /// The node as an `atlas-…:` link, used inside article Markdown.
    pub fn uri(self) -> String {
        match self {
            Self::Map(id) => format!("atlas-map:{id}"),
            Self::Article(id) => format!("atlas-doc:{id}"),
            Self::Asset(id) => format!("atlas-media:{id}"),
            Self::Record(id) => format!("atlas-record:{id}"),
            Self::Event(map, id) => format!("atlas-event:{map}/{id}"),
            Self::Entity(map, id) => format!("atlas-entity:{map}/{id}"),
            Self::Face(map, id) => format!("atlas-face:{map}/{id}"),
            Self::Edge(map, id) => format!("atlas-edge:{map}/{id}"),
            Self::Feature(map, kind, id) => format!("atlas-feature:{map}/{kind}/{id}"),
            Self::Place(map, id) => format!("atlas-place:{map}/{id}"),
        }
    }
    /// The node an `atlas-…:` link names.
    pub fn parse(uri: &str) -> Option<Self> {
        let (kind, key) = uri.split_once(':')?;
        Some(match kind {
            "atlas-map" => Self::Map(key.parse().ok()?),
            "atlas-doc" => Self::Article(key.parse().ok()?),
            "atlas-media" => Self::Asset(key.parse().ok()?),
            "atlas-record" => Self::Record(key.parse().ok()?),
            _ => {
                let (map, rest) = key.split_once('/')?;
                let map = map.parse().ok()?;
                match kind {
                    "atlas-event" => Self::Event(map, rest.parse().ok()?),
                    "atlas-entity" => Self::Entity(map, rest.parse().ok()?),
                    "atlas-face" => Self::Face(map, rest.parse().ok()?),
                    "atlas-edge" => Self::Edge(map, rest.parse().ok()?),
                    "atlas-place" => Self::Place(map, rest.parse().ok()?),
                    "atlas-feature" => {
                        let (kind, id) = rest.split_once('/')?;
                        Self::Feature(map, kind.parse().ok()?, id.parse().ok()?)
                    }
                    _ => return None,
                }
            }
        })
    }
}

/// The node of a drawn feature (its kind packed as a number).
pub fn feature(board: BookId, feature: FeatureRef) -> Node {
    let (kind, id) = match feature {
        FeatureRef::River(id) => (0, id),
        FeatureRef::Area(id) => (1, id),
        FeatureRef::Text(id) => (2, id),
        FeatureRef::Symbol(id) => (3, id),
        FeatureRef::Route(id) => (4, id),
    };
    Node::Feature(board, kind, id.0)
}
/// The feature a packed node names.
fn unpack_feature(kind: u8, id: u64) -> Option<FeatureRef> {
    let id = LineId(id);
    Some(match kind {
        0 => FeatureRef::River(id),
        1 => FeatureRef::Area(id),
        2 => FeatureRef::Text(id),
        3 => FeatureRef::Symbol(id),
        4 => FeatureRef::Route(id),
        _ => return None,
    })
}

/// Catalogue data shared by book items: category, tags, description and
/// the years it is shown (both ends included).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub category: String,
    pub tags: String,
    pub description: String,
    pub from: Option<i32>,
    pub until: Option<i32>,
}

impl Meta {
    /// Shown in `year` (always, without a year).
    pub fn visible(&self, year: Option<i32>) -> bool {
        year.is_none_or(|y| self.from.is_none_or(|v| y >= v) && self.until.is_none_or(|v| y <= v))
    }
    /// Whether the category, tags or description contain `term` (lower case).
    pub fn matches(&self, term: &str) -> bool {
        [&self.category, &self.tags, &self.description]
            .into_iter()
            .any(|v| v.to_lowercase().contains(term))
    }
}

/// A text page in Markdown, with attached assets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Article {
    pub name: String,
    pub markdown: String,
    pub meta: Meta,
    pub attachments: BTreeSet<BookId>,
}
/// A media file kept in the project (image, model…).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub bytes: Blob,
}
/// A named point on a board, a link end that is not a map object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub board: BookId,
    pub name: String,
    pub point: LonLat,
}
/// A board: its document (none for the board being worked on, which is
/// the working document itself) and catalogue data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub doc: Option<Arc<Document>>,
    pub meta: Meta,
}
/// Which year a linked board opens in: as it was left, the year of the
/// board the link starts from, or a fixed year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeLink {
    #[default]
    Keep,
    Inherit,
    Fixed(i32),
}
/// A link between two nodes, with a label and the years it holds. A child
/// link makes a board a sub-map of a board or of an object on it
/// (hierarchy without cycles); other links are cross references.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub from: Node,
    pub to: Node,
    pub child: bool,
    pub label: String,
    pub time: TimeLink,
    pub from_year: Option<i32>,
    pub until_year: Option<i32>,
}

impl Link {
    /// A link with no label, keeping the target's year, holding in every year.
    pub fn new(from: Node, to: Node, child: bool) -> Self {
        Self {
            from,
            to,
            child,
            label: String::new(),
            time: TimeLink::Keep,
            from_year: None,
            until_year: None,
        }
    }
    /// Holds in `year` (always, without a year).
    pub fn visible(&self, year: Option<i32>) -> bool {
        year.is_none_or(|y| {
            self.from_year.is_none_or(|v| y >= v) && self.until_year.is_none_or(|v| y <= v)
        })
    }
    /// The year the target opens in, given the source's year (`None`: leave
    /// the target's year as it is).
    pub fn year(&self, source: Option<i32>) -> Option<Option<i32>> {
        match self.time {
            TimeLink::Keep => None,
            TimeLink::Inherit => Some(source),
            TimeLink::Fixed(y) => Some(Some(y)),
        }
    }
}

/// The project: the board being worked on, every board, article, asset,
/// place and link by id, catalogue data of events, the world-view catalogue,
/// and anchor points that let links find faces and borders again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldBook {
    pub current: BookId,
    next: BookId,
    pub boards: OrdMap<BookId, Board>,
    pub articles: OrdMap<BookId, Arc<Article>>,
    pub assets: OrdMap<BookId, Attachment>,
    pub places: OrdMap<BookId, Place>,
    pub links: OrdMap<BookId, Link>,
    pub event_meta: OrdMap<(BookId, u32), Meta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worldview: Option<Arc<crate::worldview::Catalog>>,
    #[serde(default, skip_serializing_if = "OrdMap::is_empty")]
    pub anchors: OrdMap<Node, LonLat>,
}

impl Default for WorldBook {
    fn default() -> Self {
        Self {
            current: ROOT,
            next: 1,
            boards: std::iter::once((ROOT, Board::default())).collect(),
            articles: OrdMap::new(),
            assets: OrdMap::new(),
            places: OrdMap::new(),
            links: OrdMap::new(),
            event_meta: OrdMap::new(),
            worldview: None,
            anchors: OrdMap::new(),
        }
    }
}
impl WorldBook {
    /// The board being worked on (the root without a book).
    pub fn current(doc: &Document) -> BookId {
        doc.book.as_ref().map_or(ROOT, |b| b.current)
    }
    /// The book to change (made when missing).
    pub fn edit(doc: &mut Document) -> &mut Self {
        Arc::make_mut(doc.book.get_or_insert_with(|| Arc::new(Self::default())))
    }
    /// An estimate of the bytes of article text (bodies, names, descriptions)
    /// and asset data that an undo step keeps alive by holding `before`
    /// (removed or replaced since), for the history's memory limit.
    pub(crate) fn retained_bytes(before: &Document, after: &Document) -> usize {
        use imbl::ordmap::DiffItem;
        let Some(old) = &before.book else { return 0 };
        if after.book.as_ref().is_some_and(|new| Arc::ptr_eq(old, new)) {
            return 0;
        }
        let empty = Self::default();
        let new = after.book.as_deref().unwrap_or(&empty);
        let articles: usize = old
            .articles
            .diff(&new.articles)
            .map(|change| match change {
                DiffItem::Remove(_, article)
                | DiffItem::Update {
                    old: (_, article), ..
                } => {
                    article.markdown.capacity()
                        + article.name.capacity()
                        + article.meta.description.capacity()
                }
                DiffItem::Add(_, _) => 0,
            })
            .sum();
        let assets: usize = old
            .assets
            .diff(&new.assets)
            .map(|change| match change {
                DiffItem::Remove(_, asset) => asset.bytes.0.capacity(),
                DiffItem::Update {
                    old: (_, asset),
                    new: (_, updated),
                } if !Arc::ptr_eq(&asset.bytes.0, &updated.bytes.0) => asset.bytes.0.capacity(),
                _ => 0,
            })
            .sum();
        articles + assets
    }
    /// A new id.
    fn alloc(&mut self) -> BookId {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .expect("project id space exhausted");
        id
    }
    /// The document of board `id`: `current` for the board being worked on.
    pub fn map<'a>(&'a self, current: &'a Document, id: BookId) -> Option<&'a Document> {
        if self.current == id {
            Some(current)
        } else {
            self.boards.get(&id)?.doc.as_deref()
        }
    }
    /// As [`WorldBook::map`] from the working document (which may have no book).
    pub fn active_map<'a>(doc: &'a Document, id: BookId) -> Option<&'a Document> {
        if let Some(book) = &doc.book {
            book.map(doc, id)
        } else {
            (id == ROOT).then_some(doc)
        }
    }
    /// Store a document as a new board (its own book dropped).
    pub fn add_map(&mut self, mut doc: Document) -> BookId {
        doc.book = None;
        let id = self.alloc();
        self.boards.insert(
            id,
            Board {
                doc: Some(Arc::new(doc)),
                meta: Meta::default(),
            },
        );
        id
    }
    /// A new empty article.
    pub fn add_article(&mut self, name: String) -> BookId {
        let id = self.alloc();
        self.articles.insert(
            id,
            Arc::new(Article {
                name,
                ..Default::default()
            }),
        );
        id
    }
    /// Store a media file.
    pub fn add_asset(&mut self, asset: Attachment) -> BookId {
        let id = self.alloc();
        self.assets.insert(id, asset);
        id
    }
    /// A named place on the board being worked on.
    pub fn add_place(&mut self, name: String, point: LonLat) -> Node {
        let id = self.alloc();
        self.places.insert(
            id,
            Place {
                board: self.current,
                name,
                point,
            },
        );
        Node::Place(self.current, id)
    }
    /// Work on board `id`: the working document is stored in the book and the
    /// board's document becomes the working one (it carries the book); with
    /// `year`, that board is then set to it.
    pub fn switch(doc: &mut Document, id: BookId, year: Option<Option<i32>>) -> Result<(), String> {
        let active = Self::current(doc);
        if active != id {
            if doc
                .book
                .as_ref()
                .and_then(|b| b.boards.get(&id))
                .and_then(|b| b.doc.as_ref())
                .is_none()
            {
                return Err("找不到目标画板".into());
            }
            let mut archive = doc.book.take().unwrap();
            let book = Arc::make_mut(&mut archive);
            let next = book.boards.get_mut(&id).unwrap().doc.take().unwrap();
            let previous = std::mem::replace(doc, Arc::unwrap_or_clone(next));
            book.boards.get_mut(&active).unwrap().doc = Some(Arc::new(previous));
            book.current = id;
            doc.book = Some(archive);
        }
        if let Some(year) = year {
            doc.set_year(year);
        }
        Ok(())
    }
    /// The name to show for a node; `None` when it no longer exists.
    pub fn label(&self, doc: &Document, node: Node) -> Option<String> {
        Some(match node {
            Node::Map(id) => self.map(doc, id)?.meta.name.clone(),
            Node::Article(id) => self.articles.get(&id)?.name.clone(),
            Node::Asset(id) => self.assets.get(&id)?.name.clone(),
            Node::Record(id) => self.worldview.as_ref()?.records.get(&id)?.name.clone(),
            Node::Event(id, event) => self.map(doc, id)?.event(event)?.name.clone(),
            Node::Entity(id, e) => self.map(doc, id)?.entities.get(&EntityId(e))?.name.clone(),
            Node::Face(id, f) => {
                self.map(doc, id)?.topo.faces.get(&FaceId(f))?;
                format!("地块 {f}")
            }
            Node::Edge(id, edge) => {
                self.map(doc, id)?.topo.edges.get(&EdgeId(edge))?;
                format!("边界 {edge}")
            }
            Node::Feature(id, kind, f) => {
                let board = self.map(doc, id)?;
                let reference = unpack_feature(kind, f)?;
                let selected = board
                    .features()
                    .into_iter()
                    .find(|info| info.what == reference)?;
                if selected.name.is_empty() {
                    reference.kind_name().to_owned()
                } else {
                    selected.name
                }
            }
            Node::Place(board, id) => self
                .places
                .get(&id)
                .filter(|p| p.board == board)?
                .name
                .clone(),
        })
    }
    /// The links that start or end at `node`.
    pub fn connections(&self, node: Node) -> impl Iterator<Item = (BookId, &Link)> {
        self.links
            .iter()
            .filter(move |(_, l)| l.from == node || l.to == node)
            .map(|(id, l)| (*id, l))
    }
    /// A point that identifies a face (inside it) or a border (the middle of
    /// its middle segment),
    /// kept so the link can find the object again after renumbering.
    pub fn anchor(doc: &Document, node: Node) -> Option<LonLat> {
        let map = Self::active_map(doc, node.board()?)?;
        match node {
            Node::Face(_, id) if id != 0 => {
                let face = FaceId(id);
                map.topo.faces.get(&face)?;
                let (outer, holes) = map.topo.face_planar(face);
                let ([x, y], _) = crate::geom::interior_point(&outer, &holes)?;
                Some(LonLat::new(crate::geom::wrap_lon(x), y))
            }
            Node::Edge(_, id) => {
                let points = map.topo.edge_full(map.topo.edges.get(&EdgeId(id))?);
                let i = points.len().checked_sub(2)? / 2;
                let (a, b) = (points[i], points[i + 1]);
                Some(LonLat::new(
                    crate::geom::wrap_lon(a.lon + crate::geom::lon_delta(a.lon, b.lon) * 0.5),
                    (a.lat + b.lat) * 0.5,
                ))
            }
            _ => None,
        }
    }
    /// Geographic location of a book item, including labels and selected places.
    pub fn position(&self, doc: &Document, node: Node) -> Option<LonLat> {
        let node = self.resolve(doc, node);
        let map = self.map(doc, node.board()?)?;
        match node {
            Node::Place(board, id) => self.places.get(&id).filter(|p| p.board == board).map(|p| p.point),
            Node::Entity(_, id) => {
                let id = EntityId(id);
                let entity = map.entities.get(&id)?;
                if let Some(p) = entity.pos { return Some(p); }
                let face = map.faces_of_tree(id).into_iter().max_by(|a, b| {
                    let area = |id| map.topo.face_area(id, map.radius());
                    area(*a).total_cmp(&area(*b))
                })?;
                Self::anchor(doc, Node::Face(node.board()?, face.0))
            }
            Node::Event(_, id) => map.focus(map.event(id)?.focus?).map(|f| f.center()),
            Node::Feature(_, kind, id) => map.feature_position(unpack_feature(kind, id)?),
            _ => Self::anchor(doc, node),
        }
    }

    /// The node itself; for a face or border that is gone, the one now at its
    /// anchor point if there is one (else the node as it was).
    pub fn resolve(&self, doc: &Document, node: Node) -> Node {
        let Some(point) = self.anchors.get(&node) else {
            return node;
        };
        let Some(map) = node.board().and_then(|id| self.map(doc, id)) else {
            return node;
        };
        match node {
            Node::Face(board, id) if !map.topo.faces.contains_key(&FaceId(id)) => {
                let face = map.topo.face_at(*point);
                if face.0 != 0 {
                    Node::Face(board, face.0)
                } else {
                    node
                }
            }
            Node::Edge(board, id) if !map.topo.edges.contains_key(&EdgeId(id)) => map
                .topo
                .nearest_on_edge(*point, 0.0001)
                .map_or(node, |(edge, _, _)| Node::Edge(board, edge.0)),
            _ => node,
        }
    }
    /// The links at `node`, also through anchors (a face or border renumbered).
    pub fn connections_at<'a>(
        &'a self,
        doc: &'a Document,
        node: Node,
    ) -> impl Iterator<Item = (BookId, &'a Link)> {
        self.links
            .iter()
            .filter(move |(_, link)| {
                self.resolve(doc, link.from) == node
                    || self.resolve(doc, link.to) == node
                    || link.from == node
                    || link.to == node
            })
            .map(|(id, link)| (*id, link))
    }
    /// Keep the anchor point of a face or border that is being linked.
    pub fn register_anchor(doc: &mut Document, node: Node) {
        if let Some(anchor) = Self::anchor(doc, node) {
            Self::edit(doc).anchors.insert(node, anchor);
        }
    }
    /// Add a link (checked).
    pub fn add_link(&mut self, link: Link) -> Result<BookId, String> {
        self.check_link(&link, None)?;
        let id = self.alloc();
        self.links.insert(id, link);
        Ok(id)
    }
    /// Replace a link (checked as if it were new).
    pub fn update_link(&mut self, id: BookId, link: Link) -> Result<(), String> {
        if !self.links.contains_key(&id) {
            return Err("链接已解除".into());
        }
        self.check_link(&link, Some(id))?;
        self.links.insert(id, link);
        Ok(())
    }
    /// Two different ends, years in order; a child link must go from a board
    /// (or an object on it) to another board, never to the root, and must not
    /// make a cycle among the boards there are (`except`: the link being
    /// replaced). Whether its boards exist is not checked here.
    fn check_link(&self, link: &Link, except: Option<BookId>) -> Result<(), String> {
        if link.from == link.to {
            return Err("链接需要两个不同的对象".into());
        }
        if matches!((link.from_year,link.until_year),(Some(a),Some(b)) if a>b) {
            return Err("链接结束年早于开始年".into());
        }
        if link.child {
            let (Some(parent), Node::Map(child)) = (link.from.board(), link.to) else {
                return Err("层级链接需从画板、地图对象或事件指向一张画板".into());
            };
            if child == ROOT || self.descendants_except(child, except).contains(&parent) {
                return Err("该层级链接会形成环路，请使用交叉链接".into());
            }
        }
        Ok(())
    }
    /// `root` and the boards below it through child links (breadth first,
    /// each once), leaving out link `except`.
    fn descendants_except(&self, root: BookId, except: Option<BookId>) -> Vec<BookId> {
        // Expand each board at most once. Shared children are exported once.
        let mut by_parent = std::collections::BTreeMap::<BookId, Vec<BookId>>::new();
        for (_, l) in self
            .links
            .iter()
            .filter(|(id, l)| Some(**id) != except && l.child)
        {
            match (l.from.board(), l.to) {
                (Some(parent), Node::Map(child))
                    if self.boards.contains_key(&parent) && self.boards.contains_key(&child) =>
                {
                    by_parent.entry(parent).or_default().push(child);
                }
                _ => {}
            }
        }
        let mut seen = BTreeSet::new();
        let mut result = Vec::new();
        let mut pending = VecDeque::from([root]);
        while let Some(board) = pending.pop_front() {
            if !seen.insert(board) {
                continue;
            }
            result.push(board);
            if let Some(children) = by_parent.get(&board) {
                pending.extend(children.iter().copied());
            }
        }
        result
    }
    /// Board `root` and every board below it through child links.
    pub fn descendants(&self, root: BookId) -> Vec<BookId> {
        self.descendants_except(root, None)
    }
    /// Drop relationships, anchors and metadata belonging to the removed object.
    pub fn unlink(&mut self, node: Node) {
        let matches = |item: Node| {
            item == node || matches!(node, Node::Map(id) if item.board() == Some(id))
        };
        remove_matching(&mut self.links, |_, link| matches(link.from) || matches(link.to));
        remove_matching(&mut self.anchors, |node, _| matches(*node));
        match node {
            Node::Map(id) => {
                remove_matching(&mut self.places, |_, place| place.board == id);
                remove_matching(&mut self.event_meta, |(board, _), _| *board == id);
            }
            Node::Event(board, event) => { self.event_meta.remove(&(board, event)); }
            _ => {}
        }
    }

    /// Delete a library item and its links without deleting linked objects.
    pub fn remove_item(doc: &mut Document, node: Node) -> Result<(), String> {
        let book = doc.book.as_deref().ok_or("工程没有资料库")?;
        if book.label(doc, node).is_none() {
            return Err("资料项目已不存在".into());
        }
        if matches!(node, Node::Map(id) if id != ROOT && book.current == id) {
            Self::switch(doc, ROOT, None)?;
        }
        let current = Self::current(doc);
        if let Node::Event(board, event) = node {
            if board == current {
                doc.remove_event(event)?;
            } else {
                let map = Self::edit(doc).boards.get_mut(&board)
                    .and_then(|entry| entry.doc.as_mut()).ok_or("找不到画板")?;
                Arc::make_mut(map).remove_event(event)?;
            }
        }
        if let Node::Asset(id) = node {
            clear_model(doc, id);
        }
        let archive = Self::edit(doc);
        match node {
            Node::Article(id) => { archive.articles.remove(&id); }
            Node::Map(id) if id != ROOT => { archive.boards.remove(&id); }
            Node::Event(_, _) => {}
            Node::Place(_, id) => { archive.places.remove(&id); }
            Node::Asset(id) => {
                archive.assets.remove(&id);
                let referencing: Vec<_> = archive.articles.iter()
                    .filter_map(|(key, a)| a.attachments.contains(&id).then_some(*key)).collect();
                for key in referencing {
                    Arc::make_mut(archive.articles.get_mut(&key).unwrap()).attachments.remove(&id);
                }
                let boards: Vec<_> = archive.boards.keys().copied().collect();
                for board in boards {
                    let entry = archive.boards.get_mut(&board).unwrap();
                    if let Some(map) = &mut entry.doc {
                        if map.star_chart.is_some() {
                            clear_model(Arc::make_mut(map), id);
                        }
                    }
                }
            }
            _ => return Err("请在此项目的编辑面板中删除。".into()),
        }
        archive.unlink(node);
        Ok(())
    }

    /// The root and the working board exist; every other board has its own
    /// document without a book; ids are below the counter; the world view is valid.
    pub fn validate(&self) -> Result<(), String> {
        if !self.boards.contains_key(&ROOT) || !self.boards.contains_key(&self.current) {
            return Err("资料工程缺少活动画板或顶层地图".into());
        }
        if self.boards.iter().any(|(id, b)| {
            if *id == self.current {
                b.doc.is_some()
            } else {
                b.doc.as_ref().is_none_or(|d| d.book.is_some())
            }
        }) {
            return Err("资料工程画板快照不完整".into());
        }
        let max = self
            .boards
            .keys()
            .chain(self.articles.keys())
            .chain(self.assets.keys())
            .chain(self.places.keys())
            .chain(self.links.keys())
            .copied()
            .max()
            .unwrap_or(0);
        if let Some(catalog) = &self.worldview {
            catalog.validate()?;
        }
        if self.next <= max {
            return Err("资料工程标识序列无效".into());
        }
        Ok(())
    }
}


/// Remove a deleted asset from the star chart's bodies that use it as a 3D model.
fn clear_model(doc: &mut Document, asset: BookId) {
    let Some(chart) = &mut doc.star_chart else { return };
    let chart = Arc::make_mut(chart);
    let clear = |model: &mut Option<BookId>| {
        if *model == Some(asset) {
            *model = None;
        }
    };
    clear(&mut chart.star.model);
    clear(&mut chart.home.model);
    for body in &mut chart.planets { clear(&mut body.model); }
    clear(&mut chart.moon.model);
    for moon in &mut chart.satellites { clear(&mut moon.model); }
    for star in &mut chart.companions { clear(&mut star.star.model); }
    for star in &mut chart.galaxy.stars { clear(&mut star.model); }
}


/// Remove the entries for which `matches` holds.
fn remove_matching<K: Clone + Ord, V: Clone>(items: &mut OrdMap<K, V>, mut matches: impl FnMut(&K, &V) -> bool) {
    let removed: Vec<_> = items.iter().filter(|(key, value)| matches(key, value)).map(|(key, _)| key.clone()).collect();
    for key in removed {
        items.remove(&key);
    }
}
