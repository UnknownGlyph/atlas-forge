//! Change sets: which objects differ between two document states.
//!
//! Derived by diffing snapshots instead of being recorded by each edit
//! operation, so no operation can forget to report what it touched.
//! `imbl` skips subtrees shared by both maps, so the cost is proportional
//! to the size of the change, not of the document.

use crate::doc::{Document, EntityId, FieldId};
use crate::topo::{EdgeId, FaceId, NodeId};
use imbl::ordmap::DiffItem;
use imbl::OrdMap;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangeSet {
    pub nodes: BTreeSet<NodeId>,
    pub edges: BTreeSet<EdgeId>,
    /// Faces whose record changed (geometry edits always bump `Face::rev`).
    pub faces: BTreeSet<FaceId>,
    /// Faces whose owner changed.
    pub owners: BTreeSet<FaceId>,
    pub entities: BTreeSet<EntityId>,
    pub fields: BTreeSet<FieldId>,
    pub values: BTreeSet<(EntityId, FieldId)>,
    pub rivers: bool,
    /// Streets, plots or buildings of the town plan.
    pub urban: bool,
    /// Style, theme, metadata or current year.
    pub settings: bool,
    /// Rough number of bytes held only by the *old* state (what a snapshot
    /// of it costs to keep alive), see [`ChangeSet::between`].
    pub old_bytes: usize,
}

/// imbl B-tree nodes hold up to 64 entries; a changed key forces the
/// leaf-to-root path to be copied.
const NODE_ENTRIES: usize = 64;
const PATH_DEPTH: usize = 3;

fn diff_map<K: Ord + Copy, V: PartialEq>(
    a: &OrdMap<K, V>,
    b: &OrdMap<K, V>,
    out: &mut BTreeSet<K>,
    bytes: &mut usize,
    value_bytes: impl Fn(&V) -> usize,
) {
    let mut changed = 0usize;
    for d in a.diff(b) {
        match d {
            DiffItem::Add(k, _) => {
                out.insert(*k);
            }
            DiffItem::Update { old: (k, v), .. } | DiffItem::Remove(k, v) => {
                out.insert(*k);
                *bytes += value_bytes(v);
            }
        }
        changed += 1;
    }
    if changed > 0 {
        // copied tree nodes: at most one path per changed key, and never
        // more than the old tree itself (its leaves and the nodes above)
        let leaves = changed.min(a.len() / NODE_ENTRIES + 1);
        let entries = (leaves * PATH_DEPTH * NODE_ENTRIES).min(a.len() + a.len() / NODE_ENTRIES + NODE_ENTRIES);
        *bytes += entries * std::mem::size_of::<(K, V)>();
    }
}

impl ChangeSet {
    pub fn between(a: &Document, b: &Document) -> Self {
        let mut c = ChangeSet::default();
        let mut bytes = 0;
        diff_map(&a.topo.nodes, &b.topo.nodes, &mut c.nodes, &mut bytes, |_| 0);
        diff_map(&a.topo.edges, &b.topo.edges, &mut c.edges, &mut bytes, |e| e.pts.capacity() * 16);
        diff_map(&a.topo.faces, &b.topo.faces, &mut c.faces, &mut bytes, |f| {
            (f.outer.capacity() + f.holes.iter().map(|h| h.capacity()).sum::<usize>()) * 16 + f.holes.capacity() * 24
        });
        diff_map(&a.owner, &b.owner, &mut c.owners, &mut bytes, |_| 0);
        diff_map(&a.entities, &b.entities, &mut c.entities, &mut bytes, |e| e.name.len() + e.short.len() + e.code.len() + e.note.len());
        diff_map(&a.fields, &b.fields, &mut c.fields, &mut bytes, |f| f.key.len() + f.name.len() + f.expr.as_ref().map_or(0, |s| s.len()));
        diff_map(&a.values, &b.values, &mut c.values, &mut bytes, |s| s.by_year.len() * 64);
        let mut rivers = BTreeSet::new();
        diff_map(&a.rivers, &b.rivers, &mut rivers, &mut bytes, |r| r.pts.capacity() * 16);
        c.rivers = !rivers.is_empty();
        // The flattened river/area and its editable Bézier handles are
        // distinct allocations retained by undo when a curve is replaced.
        if !a.curves.ptr_eq(&b.curves) {
            for change in a.curves.diff(&b.curves) {
                if let DiffItem::Remove(_, curve) | DiffItem::Update { old: (_, curve), .. } = change {
                    bytes += curve.nodes.capacity() * std::mem::size_of::<crate::curve::CurveNode>();
                }
            }
        }
        if !a.symbols.ptr_eq(&b.symbols) {
            let mut symbols = BTreeSet::new();
            diff_map(&a.symbols, &b.symbols, &mut symbols, &mut bytes, |s| {
                s.name.capacity() + s.glyph.capacity() + s.legend.capacity()
            });
            // Count replaced pixel data once per edit, even when several marks
            // shared it. Moving a mark retains the same art and costs no pixels.
            if symbols.iter().any(|id| a.symbols.get(id).and_then(|s| s.pixels.as_ref())
                .is_some_and(|art| b.symbols.get(id).and_then(|s| s.pixels.as_ref())
                    .is_none_or(|next| !std::sync::Arc::ptr_eq(art, next))))
            {
                let mut retained: BTreeSet<_> = b.symbols.values().filter_map(|s| s.pixels.as_ref())
                    .map(std::sync::Arc::as_ptr).collect();
                for art in symbols.iter().filter_map(|id| a.symbols.get(id)?.pixels.as_ref()) {
                    if retained.insert(std::sync::Arc::as_ptr(art)) {
                        bytes += std::mem::size_of_val(art.pixels());
                    }
                }
            }
        }
        // the town plan: what the old state alone still holds of removed or
        // replaced streets, plots and buildings (parts the two share are
        // skipped by the diff)
        let shared = match (&a.urban, &b.urban) {
            (Some(x), Some(y)) => std::sync::Arc::ptr_eq(x, y),
            (None, None) => true,
            _ => false,
        };
        if !shared {
            let empty = crate::urban::UrbanPlan::default();
            let (ua, ub) = (a.urban.as_deref().unwrap_or(&empty), b.urban.as_deref().unwrap_or(&empty));
            let (mut streets, mut plots, mut buildings) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
            let ring = |r: &Vec<crate::geom::LonLat>| r.capacity() * std::mem::size_of::<crate::geom::LonLat>();
            diff_map(&ua.streets, &ub.streets, &mut streets, &mut bytes, |s| ring(&s.pts) + s.name.capacity());
            diff_map(&ua.plots, &ub.plots, &mut plots, &mut bytes, |p| {
                ring(&p.ring) + p.holes.iter().map(ring).sum::<usize>() + p.holes.capacity() * std::mem::size_of::<Vec<crate::geom::LonLat>>() + p.name.capacity()
            });
            diff_map(&ua.buildings, &ub.buildings, &mut buildings, &mut bytes, |b| ring(&b.ring) + b.name.capacity());
            c.urban = !(streets.is_empty() && plots.is_empty() && buildings.is_empty());
        }
        c.settings = a.style != b.style || a.theme != b.theme || a.meta != b.meta || a.year != b.year;
        if let Some(old) = &a.climate {
            if b.climate.as_ref().is_none_or(|p| !std::sync::Arc::ptr_eq(old,p)) {
                let mut kept: BTreeSet<_> = b.climate.iter().flat_map(|p|p.scenarios()).map(|s|std::sync::Arc::as_ptr(&s.cells)).collect();
                for s in old.scenarios() {
                    if kept.insert(std::sync::Arc::as_ptr(&s.cells)) {
                        bytes += s.cells.capacity() * std::mem::size_of::<crate::climate::Cell>();
                    }
                }
            }
        }
        c.old_bytes = bytes;
        c
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.edges.is_empty()
            && self.faces.is_empty()
            && self.owners.is_empty()
            && self.entities.is_empty()
            && self.fields.is_empty()
            && self.values.is_empty()
            && !self.rivers
            && !self.urban
            && !self.settings
    }

    /// Entities whose territory or own record changed: owners (before and
    /// after) of every changed face, plus changed entities themselves.
    pub fn affected_entities(&self, a: &Document, b: &Document) -> BTreeSet<EntityId> {
        let mut out: BTreeSet<EntityId> = self.entities.clone();
        for f in self.faces.iter().chain(self.owners.iter()) {
            out.extend(a.owner.get(f).copied());
            out.extend(b.owner.get(f).copied());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::LonLat;
    use crate::sample::grid_world;

    #[test]
    fn change_sets_are_local_and_complete() {
        let a = grid_world(10, 6, 4, 3);
        assert!(ChangeSet::between(&a, &a.clone()).is_empty());

        // move one shared vertex: exactly the two neighbouring faces change
        let mut b = a.clone();
        let (eid, e) = b.topo.edges.iter().find(|(_, e)| e.pts.len() > 2 && e.left != crate::BACKGROUND && e.right != crate::BACKGROUND).map(|(i, e)| (*i, e.clone())).unwrap();
        let p = e.pts[1];
        b.topo.move_vertex(crate::VertexRef::Pt { edge: eid, idx: 1 }, LonLat::new(p.lon + 0.01, p.lat)).unwrap();
        let c = ChangeSet::between(&a, &b);
        assert_eq!(c.edges, BTreeSet::from([eid]));
        assert_eq!(c.faces, BTreeSet::from([e.left, e.right]));
        let affected = c.affected_entities(&a, &b);
        assert_eq!(affected.len(), 2);
        assert!(c.old_bytes > 0);

        // ownership change only
        let mut d = a.clone();
        let other = d.countries()[0];
        d.assign(e.left, Some(other)).unwrap();
        let c = ChangeSet::between(&a, &d);
        assert!(c.faces.is_empty() && c.owners == BTreeSet::from([e.left]));
        assert!(c.affected_entities(&a, &d).contains(&other));

        // style only
        let mut s = a.clone();
        s.style.border_width = 3.0;
        let c = ChangeSet::between(&a, &s);
        assert!(c.settings && c.faces.is_empty() && c.entities.is_empty());
    }

    #[test]
    fn a_removed_town_plan_counts_what_only_the_old_state_holds() {
        use crate::history::History;
        use crate::urban::{Building, Use};
        let mut a = grid_world(4, 3, 2, 1);
        let footprint = |i: usize| {
            let (x, y) = ((i % 100) as f64 * 1e-4, (i / 100) as f64 * 1e-4);
            vec![LonLat::new(x, y), LonLat::new(x + 5e-5, y), LonLat::new(x + 5e-5, y + 5e-5), LonLat::new(x, y + 5e-5)]
        };
        for i in 0..10_000 {
            a.urban_mut().add_building(Building::new(footprint(i), 3, Use::Housing));
        }
        let rings: usize = a.urban().buildings.values().map(|b| b.ring.capacity() * std::mem::size_of::<LonLat>()).sum();
        // nothing changed: nothing retained
        assert_eq!(ChangeSet::between(&a, &a.clone()).old_bytes, 0);
        // the plan removed whole: at least every footprint is held by the old state
        let mut gone = a.clone();
        gone.urban = None;
        let c = ChangeSet::between(&a, &gone);
        assert!(c.urban && !c.is_empty());
        assert!(c.old_bytes >= rings, "{} bytes counted for {rings} bytes of footprints", c.old_bytes);
        // one building moved: about one footprint and the copied tree path, not the town
        let mut one = a.clone();
        let id = *one.urban().buildings.keys().next().unwrap();
        one.urban_mut().buildings.get_mut(&id).unwrap().ring[0].lon += 1e-5;
        let c = ChangeSet::between(&a, &one);
        assert!(c.urban && c.old_bytes > 0 && c.old_bytes < rings / 10, "{} bytes for one building", c.old_bytes);
        // the history drops the oldest whole-town replacements once over its budget
        let mut history = History::default();
        (history.budget_bytes, history.min_keep) = (rings * 3, 1);
        let mut doc = a.clone();
        let mut largest = 0;
        for round in 0..6 {
            let before = doc.clone();
            let mut plan = crate::urban::UrbanPlan::default();
            for i in 0..10_000 {
                plan.add_building(Building::new(footprint(i + round), 2, Use::Housing));
            }
            doc.urban = Some(std::sync::Arc::new(plan));
            let step = ChangeSet::between(&before, &doc).old_bytes;
            largest = largest.max(step);
            history.push("替换街区", before, &doc);
            // over the budget by at most the steps it must keep
            assert!(history.memory_bytes() <= (rings * 3).max(largest), "round {round}: {} bytes kept", history.memory_bytes());
        }
        // a whole town replaced costs about its footprints and its tree, no more
        assert!(largest < rings * 3, "{largest} bytes for a town of {rings} bytes of footprints");
        assert!(history.len() < 6 && !history.is_empty(), "{} steps kept", history.len());
    }
}
