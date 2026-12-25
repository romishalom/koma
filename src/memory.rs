//! Garbage collector references and logic (mark-and-sweep).

use std::collections::HashSet;

use crate::runtime::HeapObject;

/// Index handle pointing into a [`crate::memory::heap::GcHeap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GcRef(pub usize);

/// Configuration parameters controlling mark-and-sweep collection cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcConfig {
    /// Number of allocations before the first collection attempt.
    pub initial_threshold: usize,
    /// Multiplier applied to the heap threshold when live objects stay high.
    pub growth_factor: usize,
}

impl Default for GcConfig {
    fn default() -> Self {
        Self {
            initial_threshold: 64,
            growth_factor: 2,
        }
    }
}

/// Internal slot entry in [`GcHeap`].
#[derive(Debug)]
struct HeapSlot {
    object: Option<HeapObject>,
    marked: bool,
}

/// Garbage-collected heap for Koma heap objects.
#[derive(Debug)]
pub struct GcHeap {
    slots: Vec<HeapSlot>,
    free_list: Vec<usize>,
    allocations_since_gc: usize,
    threshold: usize,
    growth_factor: usize,
}

impl Default for GcHeap {
    fn default() -> Self {
        Self::new(GcConfig::default())
    }
}

impl GcHeap {
    /// Creates a new [`GcHeap`] using the provided [`GcConfig`].
    pub fn new(config: GcConfig) -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            allocations_since_gc: 0,
            threshold: config.initial_threshold.max(1),
            growth_factor: config.growth_factor.max(2),
        }
    }

    /// Allocates a [`HeapObject`] on the heap and returns its [`GcRef`].
    pub fn alloc(&mut self, object: HeapObject) -> GcRef {
        self.allocations_since_gc += 1;
        if let Some(idx) = self.free_list.pop() {
            self.slots[idx] = HeapSlot {
                object: Some(object),
                marked: false,
            };
            GcRef(idx)
        } else {
            let idx = self.slots.len();
            self.slots.push(HeapSlot {
                object: Some(object),
                marked: false,
            });
            GcRef(idx)
        }
    }

    /// Borrows an immutable reference to a live [`HeapObject`].
    pub fn get(&self, gc_ref: GcRef) -> Option<&HeapObject> {
        self.slots.get(gc_ref.0)?.object.as_ref()
    }

    /// Borrows a mutable reference to a live [`HeapObject`].
    pub fn get_mut(&mut self, gc_ref: GcRef) -> Option<&mut HeapObject> {
        self.slots.get_mut(gc_ref.0)?.object.as_mut()
    }

    /// Returns `true` when allocation pressure has reached the collection threshold.
    pub fn should_collect(&self) -> bool {
        self.allocations_since_gc >= self.threshold
    }

    /// Runs mark-and-sweep garbage collection from `roots`, returning reclaimed slot count.
    pub fn collect(&mut self, roots: &[GcRef]) -> usize {
        for slot in &mut self.slots {
            slot.marked = false;
        }

        let mut worklist: Vec<GcRef> = roots.to_vec();
        let mut visited: HashSet<usize> = HashSet::new();

        while let Some(gc_ref) = worklist.pop() {
            if !visited.insert(gc_ref.0) {
                continue;
            }
            if let Some(slot) = self.slots.get_mut(gc_ref.0) {
                if slot.object.is_none() {
                    continue;
                }
                slot.marked = true;
                if let Some(obj) = slot.object.as_ref() {
                    obj.trace(&mut worklist);
                }
            }
        }

        let mut freed = 0;
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if slot.object.is_some() && !slot.marked {
                slot.object = None;
                slot.marked = false;
                self.free_list.push(idx);
                freed += 1;
            }
        }

        self.allocations_since_gc = 0;
        if self.live_count() >= self.threshold {
            self.threshold = self.threshold.saturating_mul(self.growth_factor);
        }
        freed
    }

    /// Returns the number of currently occupied slots on the heap.
    pub fn live_count(&self) -> usize {
        self.slots.iter().filter(|s| s.object.is_some()).count()
    }
}