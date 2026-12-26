//! Garbage collector references and logic (mark-and-sweep).

use crate::runtime::HeapObject;

/// Opaque index into [`crate::memory::heap::GcHeap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GcRef(pub usize);

/// GC threshold and growth configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcConfig {
    /// Allocations before triggering the first GC sweep.
    pub initial_threshold: usize,
    /// Heap growth factor when live object count stays near threshold.
    pub growth_factor: usize,
}

impl Default for GcConfig {
    fn default() -> Self {
        Self {
            initial_threshold: 128,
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
    total_collections: usize,
    total_freed: usize,
}

impl Default for GcHeap {
    fn default() -> Self {
        Self::new(GcConfig::default())
    }
}

impl GcHeap {
    /// Creates a new [`GcHeap`] with `config`.
    pub fn new(config: GcConfig) -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            allocations_since_gc: 0,
            threshold: config.initial_threshold.max(1),
            growth_factor: config.growth_factor.max(2),
            total_collections: 0,
            total_freed: 0,
        }
    }

    /// Allocates a [`HeapObject`] and returns its [`GcRef`].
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

    /// Borrows an immutable [`HeapObject`] at `gc_ref`.
    pub fn get(&self, gc_ref: GcRef) -> Option<&HeapObject> {
        self.slots.get(gc_ref.0)?.object.as_ref()
    }

    /// Borrows a mutable [`HeapObject`] at `gc_ref`.
    pub fn get_mut(&mut self, gc_ref: GcRef) -> Option<&mut HeapObject> {
        self.slots.get_mut(gc_ref.0)?.object.as_mut()
    }

    /// Returns `true` when allocation pressure meets or exceeds `threshold`.
    pub fn should_collect(&self) -> bool {
        self.allocations_since_gc >= self.threshold
    }

    /// Marks reachable objects starting from `roots` and sweeps unreachable slots.
    pub fn collect(&mut self, roots: &[GcRef]) -> usize {
        for slot in &mut self.slots {
            slot.marked = false;
        }

        let mut mark_stack: Vec<GcRef> = roots.to_vec();
        while let Some(gc_ref) = mark_stack.pop() {
            if let Some(slot) = self.slots.get_mut(gc_ref.0) {
                if slot.marked || slot.object.is_none() {
                    continue;
                }
                slot.marked = true;
                if let Some(obj) = slot.object.as_ref() {
                    obj.trace(&mut mark_stack);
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
        self.total_collections += 1;
        self.total_freed += freed;
        if self.live_count() >= self.threshold {
            self.threshold = self.threshold.saturating_mul(self.growth_factor);
        }
        freed
    }

    /// Returns the number of currently live objects on the heap.
    pub fn live_count(&self) -> usize {
        self.slots.iter().filter(|s| s.object.is_some()).count()
    }

    /// Returns cumulative number of GC sweeps performed.
    pub fn collections_count(&self) -> usize {
        self.total_collections
    }

    /// Returns cumulative number of heap objects reclaimed across all sweeps.
    pub fn freed_count(&self) -> usize {
        self.total_freed
    }
}