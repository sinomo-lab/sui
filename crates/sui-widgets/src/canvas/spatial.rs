//! A uniform grid for canvas items in a single coordinate space.

use std::collections::HashMap;
use sui_core::{Point, Rect};

const DEFAULT_CELL_SIZE: f32 = 256.;
const MAX_ITEM_CELLS: i64 = 1024;
const MAX_QUERY_CELLS: i64 = 4096;
type Cell = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellRange {
    first: Cell,
    last: Cell,
}

impl CellRange {
    fn for_rect(area: Rect, size: f32, limit: i64) -> Option<Self> {
        if !valid(area) {
            // No cells. In particular a reversed X range must not still
            // walk billions of rows for a very tall invalid rectangle.
            return Some(Self {
                first: (0, 0),
                last: (-1, -1),
            });
        }
        let first = cell(area.origin, size);
        let last = cell(Point::new(area.max_x(), area.max_y()), size);
        let width = i64::from(last.0) - i64::from(first.0) + 1;
        let height = i64::from(last.1) - i64::from(first.1) + 1;
        (width.saturating_mul(height) <= limit).then_some(Self { first, last })
    }

    fn cells(self) -> impl Iterator<Item = Cell> {
        (self.first.1..=self.last.1)
            .flat_map(move |y| (self.first.0..=self.last.0).map(move |x| (x, y)))
    }
}

fn valid(rect: Rect) -> bool {
    rect.width() >= 0.
        && rect.height() >= 0.
        && rect.x().is_finite()
        && rect.y().is_finite()
        && rect.max_x().is_finite()
        && rect.max_y().is_finite()
}

fn cell(point: Point, size: f32) -> Cell {
    (
        (point.x / size).floor() as i32,
        (point.y / size).floor() as i32,
    )
}

/// Opaque handle to one entry in a particular [`CanvasSpatialIndex`].
/// Removing an entry or clearing the index invalidates its handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CanvasItemId {
    slot: usize,
    generation: u64,
}

#[derive(Debug, Clone)]
struct Entry<T> {
    generation: u64,
    bounds: Rect,
    first: Cell,
    value: T,
}

/// A spatial index for broad-phase picking, marquee selection and culling.
///
/// Supply bounds and queries in the same coordinate space. A world-space
/// index can stay unchanged during pan and zoom. Store application IDs,
/// paint order or other small payloads and test precise shapes only for the
/// returned candidates. Visitors receive each matching entry once, in
/// unspecified order, without allocating a temporary collection.
///
/// Oversized items and queries use a linear fallback to bound grid work.
/// Nonfinite bounds and negative extents are excluded from queries. A
/// zero-size item can be picked at its exact location with [`Self::visit_point`].
#[derive(Debug, Clone)]
pub struct CanvasSpatialIndex<T> {
    size: f32,
    cells: HashMap<Cell, Vec<usize>>,
    overflow: Vec<usize>,
    entries: Vec<Option<Entry<T>>>,
    free: Vec<usize>,
    generation: u64,
}

impl<T> Default for CanvasSpatialIndex<T> {
    fn default() -> Self {
        Self::new(DEFAULT_CELL_SIZE)
    }
}

impl<T> CanvasSpatialIndex<T> {
    /// The cell size should be comparable to a typical item. The default
    /// is 256 units, also used for nonpositive or nonfinite sizes.
    pub fn new(cell_size: f32) -> Self {
        Self {
            size: if cell_size.is_finite() && cell_size > 0. {
                cell_size
            } else {
                DEFAULT_CELL_SIZE
            },
            cells: HashMap::new(),
            overflow: Vec::new(),
            entries: Vec::new(),
            free: Vec::new(),
            generation: 0,
        }
    }

    pub const fn cell_size(&self) -> f32 {
        self.size
    }

    pub fn len(&self) -> usize {
        self.entries.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reserve storage for a batch of additional items.
    pub fn reserve(&mut self, additional: usize) {
        self.entries
            .reserve(additional.saturating_sub(self.free.len()));
    }

    /// Remove all items, keeping the slot and grid table allocations for reuse.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.overflow.clear();
        self.entries.clear();
        self.free.clear();
    }

    fn link(&mut self, slot: usize, range: Option<CellRange>) -> Cell {
        if let Some(range) = range {
            for key in range.cells() {
                self.cells.entry(key).or_default().push(slot);
            }
            range.first
        } else {
            self.overflow.push(slot);
            (0, 0)
        }
    }

    fn unlink(&mut self, slot: usize, range: Option<CellRange>) {
        if let Some(range) = range {
            for key in range.cells() {
                if let Some(items) = self.cells.get_mut(&key) {
                    items.retain(|&item| item != slot);
                    if items.is_empty() {
                        self.cells.remove(&key);
                    }
                }
            }
        } else {
            self.overflow.retain(|&item| item != slot);
        }
    }

    pub fn insert(&mut self, bounds: Rect, value: T) -> CanvasItemId {
        self.generation += 1;
        let generation = self.generation;
        let slot = self.free.pop().unwrap_or_else(|| {
            self.entries.push(None);
            self.entries.len() - 1
        });
        let first = self.link(slot, CellRange::for_rect(bounds, self.size, MAX_ITEM_CELLS));
        self.entries[slot] = Some(Entry {
            generation,
            bounds,
            first,
            value,
        });
        CanvasItemId { slot, generation }
    }

    fn entry(&self, id: CanvasItemId) -> Option<&Entry<T>> {
        self.entries
            .get(id.slot)?
            .as_ref()
            .filter(|e| e.generation == id.generation)
    }

    pub fn get(&self, id: CanvasItemId) -> Option<&T> {
        Some(&self.entry(id)?.value)
    }

    pub fn get_mut(&mut self, id: CanvasItemId) -> Option<&mut T> {
        let entry = self.entries.get_mut(id.slot)?.as_mut()?;
        (entry.generation == id.generation).then_some(&mut entry.value)
    }

    pub fn bounds(&self, id: CanvasItemId) -> Option<Rect> {
        Some(self.entry(id)?.bounds)
    }

    /// Move an item without changing its handle. Returns false for stale handles.
    pub fn set_bounds(&mut self, id: CanvasItemId, bounds: Rect) -> bool {
        let Some(entry) = self.entry(id) else {
            return false;
        };
        if entry.bounds == bounds {
            return true;
        }
        let old = CellRange::for_rect(entry.bounds, self.size, MAX_ITEM_CELLS);
        let new = CellRange::for_rect(bounds, self.size, MAX_ITEM_CELLS);
        if old != new {
            self.unlink(id.slot, old);
            let first = self.link(id.slot, new);
            self.entries[id.slot].as_mut().unwrap().first = first;
        }
        self.entries[id.slot].as_mut().unwrap().bounds = bounds;
        true
    }

    pub fn remove(&mut self, id: CanvasItemId) -> Option<T> {
        let bounds = self.bounds(id)?;
        self.unlink(
            id.slot,
            CellRange::for_rect(bounds, self.size, MAX_ITEM_CELLS),
        );
        self.free.push(id.slot);
        Some(self.entries[id.slot].take()?.value)
    }

    /// Visit items containing the point, including points on their boundary.
    pub fn visit_point(&self, point: Point, mut visit: impl FnMut(CanvasItemId, &T)) {
        let items = self
            .cells
            .get(&cell(point, self.size))
            .into_iter()
            .flatten();
        for &slot in items.chain(&self.overflow) {
            let entry = self.entries[slot].as_ref().unwrap();
            if entry.bounds.contains(point) {
                visit(
                    CanvasItemId {
                        slot,
                        generation: entry.generation,
                    },
                    &entry.value,
                );
            }
        }
    }

    /// Visit items with a positive-area intersection, following
    /// [`Rect::intersection`]. Inflate a thin stroke by its hit radius first.
    pub fn visit_rect(&self, area: Rect, mut visit: impl FnMut(CanvasItemId, &T)) {
        if area.is_empty() || !valid(area) {
            return;
        }
        let mut check = |slot, entry: &Entry<T>| {
            if entry.bounds.intersection(area).is_some() {
                visit(
                    CanvasItemId {
                        slot,
                        generation: entry.generation,
                    },
                    &entry.value,
                );
            }
        };
        let Some(range) = CellRange::for_rect(area, self.size, MAX_QUERY_CELLS) else {
            for (slot, entry) in self.entries.iter().enumerate() {
                if let Some(entry) = entry
                    && valid(entry.bounds)
                {
                    check(slot, entry);
                }
            }
            return;
        };
        for key in range.cells() {
            let Some(items) = self.cells.get(&key) else {
                continue;
            };
            for &slot in items {
                let entry = self.entries[slot].as_ref().unwrap();
                // The top-left cell shared by the query and item owns the
                // visit. No per-query set or mutation of shared snapshots.
                if key
                    == (
                        entry.first.0.max(range.first.0),
                        entry.first.1.max(range.first.1),
                    )
                {
                    check(slot, entry);
                }
            }
        }
        for &slot in &self.overflow {
            check(slot, self.entries[slot].as_ref().unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_survive_moves_and_expire_on_reuse_and_clear() {
        let mut grid = CanvasSpatialIndex::new(10.);
        let a = grid.insert(Rect::new(1., 1., 4., 4.), "a");
        let mut values = vec![];
        grid.visit_point(Point::new(5., 5.), |id, &v| values.push((id, v)));
        assert_eq!(values, [(a, "a")]);
        *grid.get_mut(a).unwrap() = "b";
        for bounds in [
            Rect::new(6., 6., 2., 2.),
            Rect::new(-30., -40., 25., 35.),
            Rect::new(-1e9, -1e9, 2e9, 2e9),
            Rect::new(15., 5., 4., 4.),
        ] {
            assert!(grid.set_bounds(a, bounds));
            assert_eq!(grid.bounds(a), Some(bounds));
            let mut hits = 0;
            grid.visit_point(bounds.origin, |id, &v| {
                assert_eq!((id, v), (a, "b"));
                hits += 1;
            });
            assert_eq!(hits, 1);
        }
        assert_eq!(grid.remove(a), Some("b"));
        let b = grid.insert(Rect::ZERO, "c");
        assert_ne!(a, b);
        assert!(!grid.set_bounds(a, Rect::ZERO));
        assert!(grid.remove(a).is_none());
        assert_eq!(grid.len(), 1);
        grid.clear();
        assert!(grid.is_empty());
        let c = grid.insert(Rect::ZERO, "d");
        assert!(grid.get(b).is_none());
        assert!(grid.get_mut(b).is_none());
        assert_eq!(grid.get(c), Some(&"d"));
    }

    #[test]
    fn invalid_areas_are_excluded_even_when_the_query_falls_back_to_a_scan() {
        let mut grid = CanvasSpatialIndex::new(f32::NAN);
        assert_eq!(grid.cell_size(), DEFAULT_CELL_SIZE);
        let huge = Rect::new(-1e20, -1e20, 2e20, 2e20);
        let invalid = grid.insert(Rect::new(0., 0., -512., 1e20), 0);
        grid.insert(Rect::new(f32::NAN, 0., 5., 1.), 1);
        grid.visit_rect(huge, |_, _| panic!("invalid bounds"));
        assert!(grid.set_bounds(invalid, Rect::new(0., 0., 1., 1.)));
        let mut hits = vec![];
        grid.visit_rect(huge, |id, _| hits.push(id));
        assert_eq!(hits, [invalid]);
        grid.visit_rect(Rect::new(0., 0., f32::INFINITY, 5.), |_, _| {
            panic!("invalid query")
        });
    }

    #[test]
    fn queries_match_linear_search_including_negative_cells_and_overflow() {
        let mut grid = CanvasSpatialIndex::new(16.);
        let mut items = Vec::new();
        for i in 0..150 {
            let r = Rect::new(
                (i * 41 % 468) as f32 - 234.,
                (i * 79 % 514) as f32 - 257.,
                (i * 13 % 151) as f32,
                (i * 89 % 143) as f32,
            );
            items.push((r, grid.insert(r, i)));
        }
        let huge = Rect::new(-1e16, -1e16, 2e16, 2e16);
        items.push((huge, grid.insert(huge, 150)));
        for &(query, _) in &items {
            let mut actual = vec![];
            grid.visit_rect(query, |id, &i| {
                assert_eq!(items[i].1, id);
                actual.push(i);
            });
            actual.sort_unstable();
            let expected = items
                .iter()
                .enumerate()
                .filter_map(|(i, (b, _))| b.intersection(query).map(|_| i))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
            actual.clear();
            grid.visit_point(query.origin, |_, &i| actual.push(i));
            actual.sort_unstable();
            assert_eq!(
                actual,
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (b, _))| b.contains(query.origin).then_some(i))
                    .collect::<Vec<_>>()
            );
        }
    }
}
