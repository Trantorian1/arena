#![cfg_attr(feature = "nightly", feature(allocator_api))]

//! Fixed-size arena bump allocator. Supports in-place growth and shrinking of collections.
//!
//! # Example
//!
//! ```rust
//! # #[cfg(not(feature = "nightly"))]
//! # use allocator_api2::vec::Vec;
//! # #[cfg(feature = "nightly")]
//! # use std::vec::Vec;
//! use arena_static::Arena;
//!
//! let arena = Arena::new(std::mem::size_of::<char>() * 4).unwrap();
//! let mut vec = Vec::new_in(arena);
//!
//! vec.push('a');
//! vec.push('b');
//! vec.push('c');
//! vec.push('d');
//! ```

#[cfg(not(feature = "nightly"))]
use allocator_api2::alloc::Allocator;
#[cfg(feature = "nightly")]
use std::alloc::Allocator;

#[cfg(not(feature = "nightly"))]
use allocator_api2::alloc::AllocError;
#[cfg(feature = "nightly")]
use std::alloc::AllocError;

/// Heap-allocated [`Arena`]. This is the default allocation strategy.
///
/// # Example
///
/// ```rust
/// # #[cfg(not(feature = "nightly"))]
/// # use allocator_api2::vec::Vec;
/// # #[cfg(feature = "nightly")]
/// # use std::vec::Vec;
/// use arena_static::Arena;
///
/// let arena = Arena::new(4096).unwrap();
/// let mut vec = Vec::new_in(&arena);
///
/// vec.push('a');
/// vec.push('b');
/// vec.push('c');
/// vec.push('d');
/// ```
#[derive(Debug)]
pub struct Heap;

/// Stack-allocated [`Arena`].
///
/// # Example
///
/// ```rust
/// # #[cfg(not(feature = "nightly"))]
/// # use allocator_api2::vec::Vec;
/// # #[cfg(feature = "nightly")]
/// # use std::vec::Vec;
/// use arena_static::Arena;
///
/// let mut backing = [0; 4096];
///
/// let arena = Arena::new_in(&mut backing);
/// let mut vec = Vec::new_in(&arena);
///
/// vec.push('a');
/// vec.push('b');
/// vec.push('c');
/// vec.push('d');
/// ```
#[derive(Debug)]
pub struct Stack;

mod sealed {
    pub(super) trait MemoryRegion {
        fn should_drop() -> bool;
    }

    impl MemoryRegion for super::Heap {
        fn should_drop() -> bool {
            true
        }
    }

    impl MemoryRegion for super::Stack {
        fn should_drop() -> bool {
            false
        }
    }
}

/// A fixed-size arena allocator.
///
/// # Allocation strategy
///
/// The arena supports both heap-based allocation via [`Arena::new`] as well as stack-based
/// allocation via [`Arena::new_in`].
///
/// Allocation only takes place at initialization by creating a fixed-size array of backing bytes
/// which subsequent calls to [`allocate`] will reference. Memory usage never grows at runtime,
/// meaning allocation can fail if no space is left in the arena.
///
/// Each new segment returned by the allocator follows the pattern:
///
/// ```text
/// ┌───────┬────────────────────────────────┬─────────┐
/// │...│ptr│align│allocated memory│align│ptr│align│...│
/// └───────┴────────────────────────────────┴─────────┘
///         └────────[Arena::alocate]────────┘
/// ```
///
/// Where `align` is extra padding required for memory alignment, `allocated memory` is the memory
/// segment being returned, and `ptr` is a pointer to the previous head of the arena. This way, the
/// arena is able to reference previously allocated elements for in-place optimizations.
///
/// # In-place growth
///
/// As long as the block of memory being extended is at the head of the arena, it will be grown
/// in-place instead of re-allocating. This is particularly useful for collections like `Vec`, which
/// would otherwise pollute the arena with copies of their contents on each subsequent growth.
///
/// ```rust
/// # #[cfg(not(feature = "nightly"))]
/// # use allocator_api2::vec::Vec;
/// # #[cfg(feature = "nightly")]
/// # use std::vec::Vec;
/// use arena_static::Arena;
///
/// let arena = Arena::new(std::mem::size_of::<char>() * 4).unwrap();
/// let mut vec = Vec::new_in(arena);
///
/// // Vec does not allocate upfront, allocation takes place on first push.
/// vec.push('a');
/// vec.push('b');
/// vec.push('c');
/// vec.push('d');
///
/// assert_eq!(vec.capacity(), 4);
/// let ptr = vec.as_ptr();
///
/// // Now that `vec` has reached capacity it will try and grow so as to fit
/// // new elements.
/// vec.push('e');
/// vec.push('f');
/// vec.push('g');
/// vec.push('h');
///
/// // Capacity doubles on each re-allocation.
/// assert_eq!(vec.capacity(), 8);
///
/// // Since `vec` was at the head of the arena it could be grown in-place,
/// // meaning that the address to its inner buffer didn't change and its
/// // contents didn't have to be copied over to a new location.
/// assert_eq!(vec.as_ptr(), ptr);
/// assert_eq!(vec, ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
/// ```
///
/// # In-place shrinking
///
/// Similarly to how growth is handled, shrinking is be done in-place if the block or memory being
/// shrunk is at the head of the arena.
///
/// ```rust
/// # #[cfg(not(feature = "nightly"))]
/// # use allocator_api2::vec::Vec;
/// # #[cfg(feature = "nightly")]
/// # use std::vec::Vec;
/// use arena_static::Arena;
///
/// let arena = Arena::new(std::mem::size_of::<char>() * 4).unwrap();
/// let mut vec = Vec::with_capacity_in(8, arena);
///
/// // Vec has already allocated enough space for 8 elements due to the use of
/// // `with_capacity_in`.
/// assert_eq!(vec.capacity(), 8);
/// let ptr = vec.as_ptr();
///
/// vec.push('a');
/// vec.push('b');
/// vec.push('c');
/// vec.push('d');
///
/// // Only 4 elements have been pushed, `vec` will now shrink its capacity down
/// // to 4.
/// vec.shrink_to_fit();
/// assert_eq!(vec.capacity(), 4);
///
/// // Since `vec` was at the head of the arena it could be shrunk in-place,
/// // meaning that the address to its inner buffer didn't change and its
/// // contents didn't have to be copied over to a new location.
/// assert_eq!(vec.as_ptr(), ptr);
/// assert_eq!(vec, ['a', 'b', 'c', 'd']);
/// ```
///
/// [`allocate`]: std::alloc::Allocator::allocate
#[allow(private_bounds)]
pub struct Arena<Mem: sealed::MemoryRegion = Heap> {
    alloc: std::mem::ManuallyDrop<region::Allocation>,
    head: std::cell::Cell<std::ptr::NonNull<u8>>,
    _phantom: std::marker::PhantomData<Mem>,
}

#[allow(private_bounds)]
impl<Mem: sealed::MemoryRegion> Arena<Mem> {
    /// Returns the total amount of memory the arena has access to.
    pub fn capacity(&self) -> usize {
        self.alloc.len()
    }

    /// Returns `true` if no outstanding allocations remain, i.e. the head has returned to the
    /// arena's original position.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.head.get().addr().get() == self.alloc.as_range().start
    }

    /// # Panics
    ///
    /// If this method is called while the arena has no outstanding allocation left.
    fn head_prev(&self) -> std::ptr::NonNull<u8> {
        debug_assert_ne!(self.head.get().addr().get(), self.alloc.as_range().start);

        let head = self.head.get();

        // SAFETY: each allocation is succeeded by short usize write containing the address to the
        // previous head of the arena. This head is always aligned to `usize`.
        let head_ptr = unsafe { head.cast::<usize>().sub(1) };

        debug_assert!(self.alloc.as_range().contains(&head_ptr.addr().get()));

        // SAFETY: each allocation writes the address of the previous head of the arena after the
        // allocated block of memory. The caller is responsible for ensuring this method is only
        // called after at least one allocation has taken place.
        let head_prev = unsafe { head_ptr.read() };

        debug_assert_ne!(head_prev, 0);
        debug_assert!(self.alloc.as_range().contains(&head_prev));

        // SAFETY: head_prev contains the previous head of the arena, which can never be null.
        unsafe { std::ptr::NonNull::new_unchecked(head.as_ptr().with_addr(head_prev)) }
    }

    fn with_alloc(mut alloc: region::Allocation) -> Self {
        debug_assert_ne!(alloc.as_ptr::<u8>(), std::ptr::null());

        // SAFETY: allocation succeeded, therefore `start` cannot be Null.
        let head = unsafe { std::ptr::NonNull::new_unchecked(alloc.as_mut_ptr()) };

        Self {
            alloc: std::mem::ManuallyDrop::new(alloc),
            head: std::cell::Cell::new(head),
            _phantom: std::marker::PhantomData,
        }
    }
}

impl Arena<Heap> {
    /// Tries to initialize a new arena, allocating _at least_ `size` bytes of space.
    ///
    /// # Allocation
    ///
    /// The amount of bytes allocated is rounded up to the nearest multiple of the OS' page size.
    ///
    /// # Errors
    ///
    /// If the allocation fails.
    ///
    /// # Panics
    ///
    /// If `size` is 0.
    pub fn new(size: usize) -> Result<Self, std::io::Error> {
        assert_ne!(size, 0);

        let alloc = match region::alloc(size, region::Protection::READ_WRITE) {
            Ok(alloc) => alloc,
            Err(err) => return Err(err.into_io_error()),
        };

        Ok(Self::with_alloc(alloc))
    }
}

impl Arena<Stack> {
    /// Creates a new arena from a manually provided backing slice of memory.
    ///
    /// # Allocation
    ///
    /// This method does not allocate and can be used to initialize the arena off the stack.
    ///
    /// # Panics
    ///
    /// If the backing array is empty.
    pub fn new_in(backing: &mut [u8]) -> Self {
        assert_ne!(backing, []);

        let ptr = backing.as_mut_ptr();
        let length = backing.len();

        // SAFETY: `ptr` and `length` both come from the same backing slice.
        let alloc = unsafe { region::Allocation::from_raw_parts(ptr, length) };

        Self::with_alloc(alloc)
    }
}

// SAFETY: Arena's memory is already allocated up-front and is checked for alignment and overflow
// before being returned.
unsafe impl<Mem: sealed::MemoryRegion> Allocator for Arena<Mem> {
    fn allocate(
        &self,
        layout_alloc: std::alloc::Layout,
    ) -> Result<std::ptr::NonNull<[u8]>, AllocError> {
        let cell = self.head.get();
        let ptr = cell.as_ptr();
        let head = ptr.addr();

        debug_assert!(self.alloc.as_range().contains(&head));

        let layout_size = std::alloc::Layout::new::<usize>();

        let Align {
            start: alloc_start,
            stop: alloc_stop,
        } = Align::new(ptr, head, layout_alloc)?;

        let Align {
            start: size_start,
            stop: size_stop,
        } = Align::new(ptr, alloc_stop.addr().get(), layout_size)?;

        if !self.alloc.as_range().contains(&size_stop.addr().get()) {
            return Err(AllocError);
        }

        // SAFETY: size_start is ensured to be aligned before the write and the above check
        // guarantees it lies withing allocated memory.
        unsafe { size_start.cast::<usize>().write(head) };

        debug_assert!(self.alloc.as_range().contains(&alloc_start.addr().get()));
        debug_assert!(self.alloc.as_range().contains(&alloc_stop.addr().get()));
        debug_assert!(self.alloc.as_range().contains(&size_start.addr().get()));
        debug_assert!(self.alloc.as_range().contains(&size_stop.addr().get()));

        self.head.set(size_stop);

        let len = layout_alloc.size();
        Ok(std::ptr::NonNull::slice_from_raw_parts(alloc_start, len))
    }

    unsafe fn deallocate(&self, ptr: std::ptr::NonNull<u8>, layout: std::alloc::Layout) {
        debug_assert!(!self.is_empty());
        debug_assert!(self.alloc.as_range().contains(&ptr.addr().get()));

        // `head_prev` is a pointer to the previous head of the arena. To that needs to be added the
        // offset which was necessary to have written `ptr` in the first place.
        let head_prev = self.head_prev();
        let alloc_align = head_prev.align_offset(layout.align());
        let alloc_start = head_prev.addr().get().checked_add(alloc_align).unwrap_or(0);

        // Head-allocation optimization: if the block of memory being deallocated is at the head of
        // the arena, we pop back the arena pointer to its previous value. This allows us to keep
        // benefiting from grow-in-place optimizations on multiple sequential collections as long as
        // we are careful about the way in which we allocate.
        if alloc_start == ptr.addr().get() {
            self.head.set(head_prev);
        }
    }

    unsafe fn grow(
        &self,
        ptr_prev: std::ptr::NonNull<u8>,
        layout_old: std::alloc::Layout,
        layout_new: std::alloc::Layout,
    ) -> Result<std::ptr::NonNull<[u8]>, AllocError> {
        debug_assert!(self.alloc.as_range().contains(&ptr_prev.addr().get()));

        let len_old = layout_old.size();
        let len_new = layout_new.size();

        debug_assert!(len_old <= len_new);

        // `head_prev` is a pointer to the previous head of the arena. This needs to be offset to
        // take into account alignment.
        let head_prev = self.head_prev();
        let alloc_align = head_prev.align_offset(layout_old.align());
        let alloc_start = head_prev.addr().get().checked_add(alloc_align).unwrap_or(0);

        // Head-allocation optimization: if the block of memory we want to grow is at the head of
        // the arena, we grow it in-place. This is important so that dynamically sized collections
        // like `Vec` don't end up polluting the arena on each size capacity increase.
        if alloc_start == ptr_prev.addr().get() && layout_old.align() == layout_new.align() {
            let cell = self.head.get();
            let ptr = cell.as_ptr();
            let head = ptr.addr();

            debug_assert!(self.alloc.as_range().contains(&head));

            let Some(alloc_stop) = alloc_start.checked_add(len_new) else {
                return Err(AllocError);
            };

            let Align {
                start: size_start,
                stop: size_stop,
            } = Align::new(ptr, alloc_stop, std::alloc::Layout::new::<usize>())?;

            if !self.alloc.as_range().contains(&size_stop.addr().get()) {
                return Err(AllocError);
            }

            // SAFETY: size_start is ensured to be aligned before the write and the above check
            // guarantees it lies withing allocated memory.
            unsafe { size_start.cast::<usize>().write(head_prev.addr().get()) };

            debug_assert!(self.alloc.as_range().contains(&alloc_stop));
            debug_assert!(self.alloc.as_range().contains(&size_start.addr().get()));
            debug_assert!(self.alloc.as_range().contains(&size_stop.addr().get()));

            self.head.set(size_stop);

            Ok(std::ptr::NonNull::slice_from_raw_parts(ptr_prev, len_new))
        } else {
            let ptr_new = self.allocate(layout_new)?;

            // SAFETY: because `new_layout.size()` must be greater than or equal to
            // `old_layout.size()`, both the old and new memory allocation are valid for reads and
            // writes for `old_layout.size()` bytes. Also, because the old allocation wasn't yet
            // deallocated, it cannot overlap `new_ptr`. Thus, the call to `copy_nonoverlapping` is
            // safe. The safety contract for `dealloc` must be upheld by the caller.
            unsafe {
                let src = ptr_prev.as_ptr();
                let dst = ptr_new.cast().as_ptr();
                let count = layout_old.size();

                std::ptr::copy_nonoverlapping(src, dst, count);
            }

            Ok(ptr_new)
        }
    }

    unsafe fn grow_zeroed(
        &self,
        ptr: std::ptr::NonNull<u8>,
        old_layout: std::alloc::Layout,
        new_layout: std::alloc::Layout,
    ) -> Result<std::ptr::NonNull<[u8]>, AllocError> {
        // SAFETY: `grow_zeroed` has the same safety guarantees as `grow`.
        let ptr_new = unsafe { self.grow(ptr, old_layout, new_layout)? };

        // SAFETY: `grow` returns a valid memory block. This only zeros the newly allocated bytes.
        unsafe {
            ptr_new
                .cast::<u8>()
                .add(old_layout.size())
                .as_ptr()
                .write_bytes(0, ptr_new.len() - old_layout.size());
        };

        Ok(ptr_new)
    }

    unsafe fn shrink(
        &self,
        ptr_prev: std::ptr::NonNull<u8>,
        layout_old: std::alloc::Layout,
        layout_new: std::alloc::Layout,
    ) -> Result<std::ptr::NonNull<[u8]>, AllocError> {
        debug_assert!(self.alloc.as_range().contains(&ptr_prev.addr().get()));

        let len_old = layout_old.size();
        let len_new = layout_new.size();

        debug_assert!(len_old >= len_new);

        // `head_prev` is a pointer to the previous head of the arena. This needs to be offset to
        // take into account alignment.
        let head_prev = self.head_prev();
        let alloc_align = head_prev.align_offset(layout_old.align());
        let alloc_start = head_prev.addr().get().checked_add(alloc_align).unwrap_or(0);

        if alloc_start == ptr_prev.addr().get() && layout_old.align() == layout_new.align() {
            let cell = self.head.get();
            let ptr = cell.as_ptr();
            let head = ptr.addr();

            debug_assert!(self.alloc.as_range().contains(&head));

            // SAFETY: there is not need to check for overflow since len_new <= len_old, and
            // `alloc_start + len_old` was already ensured not to overflow during allocation.
            let alloc_stop = alloc_start + len_new;
            let layout_size = std::alloc::Layout::new::<usize>();

            let Align {
                start: size_start,
                stop: size_stop,
            } = Align::new(ptr, alloc_stop, layout_size)?;

            if !self.alloc.as_range().contains(&size_stop.addr().get()) {
                return Err(AllocError);
            }

            // SAFETY: size_start is ensured to be aligned before the write and the above check
            // guarantees it lies withing allocated memory.
            unsafe { size_start.cast::<usize>().write(head_prev.addr().get()) };

            debug_assert!(self.alloc.as_range().contains(&alloc_start));
            debug_assert!(self.alloc.as_range().contains(&alloc_stop));
            debug_assert!(self.alloc.as_range().contains(&size_start.addr().get()));
            debug_assert!(self.alloc.as_range().contains(&size_stop.addr().get()));

            self.head.set(size_stop);

            // SAFETY: `alloc_start` has the same address as `ptr_prev`, which points to a previously
            // successful allocation and therefore cannot be null.
            let head_new = unsafe { std::ptr::NonNull::new_unchecked(ptr.with_addr(alloc_start)) };

            let len = layout_new.size();
            Ok(std::ptr::NonNull::slice_from_raw_parts(head_new, len))
        } else {
            let ptr_new = self.allocate(layout_new)?;

            // SAFETY: because `new_layout.size()` must be lower than or equal to
            // `old_layout.size()`, both the old and new memory allocation are valid for reads and
            // writes for `new_layout.size()` bytes. Also, because the old allocation wasn't yet
            // deallocated, it cannot overlap `new_ptr`. Thus, the call to `copy_nonoverlapping` is
            // safe. The safety contract for `dealloc` must be upheld by the caller.
            unsafe {
                let src = ptr_prev.as_ptr();
                let dst = ptr_new.as_ptr().cast();
                let count = layout_new.size();

                std::ptr::copy_nonoverlapping(src, dst, count);
            }

            Ok(ptr_new)
        }
    }
}

impl<Mem: sealed::MemoryRegion> Drop for Arena<Mem> {
    fn drop(&mut self) {
        // Rust does not support drop specialization. We use sealed trait bounds to get around those
        // limitations.
        if Mem::should_drop() {
            // SAFETY: we only drop the backing memory once, and only if it has actually been
            // allocated by `region`
            unsafe { std::mem::ManuallyDrop::drop(&mut self.alloc) };
        }
    }
}

impl std::fmt::Debug for Arena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set()
            .entry(&self.alloc.as_ptr_range::<u8>())
            .finish()
    }
}

struct Align {
    start: std::ptr::NonNull<u8>,
    stop: std::ptr::NonNull<u8>,
}

impl Align {
    fn new(ptr: *mut u8, from: usize, layout: std::alloc::Layout) -> Result<Self, AllocError> {
        let from_ptr = ptr.with_addr(from);
        let align = from_ptr.align_offset(layout.align());
        let len = layout.size();

        let Some(start) = from.checked_add(align) else {
            return Err(AllocError);
        };

        let Some(stop) = start.checked_add(len) else {
            return Err(AllocError);
        };

        debug_assert_ne!(start, 0);
        debug_assert_ne!(stop, 0);

        // SAFETY: the arena's backing array was successfully initialized and therefore cannot be
        // null, and the checked math above ensure that we cannot wrap-around back to a null value.
        unsafe {
            Ok(Align {
                start: std::ptr::NonNull::new_unchecked(ptr.with_addr(start)),
                stop: std::ptr::NonNull::new_unchecked(ptr.with_addr(stop)),
            })
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[cfg(not(feature = "nightly"))]
    use allocator_api2::vec::Vec;
    #[cfg(feature = "nightly")]
    use std::vec::Vec;

    #[cfg(not(feature = "nightly"))]
    use allocator_api2::boxed::Box;
    #[cfg(feature = "nightly")]
    use std::boxed::Box;

    /// Simple box alloc to make sure the arena doesn't contain any obvious mistakes.
    #[test]
    fn alloc_simple() {
        let arena = Arena::new(64).unwrap();

        let a = Box::new_in('a', &arena);
        let b = Box::new_in('b', &arena);
        let c = Box::new_in('c', &arena);

        assert_eq!(a.as_ref(), &'a');
        assert_eq!(b.as_ref(), &'b');
        assert_eq!(c.as_ref(), &'c');
    }

    /// The arena implements in-place growth for collections at the head of allocated memory.
    #[test]
    fn alloc_collection_grow_in_place_succeed() {
        let arena = Arena::new(64).unwrap();
        let mut vec = Vec::new_in(arena);

        assert_eq!(vec.capacity(), 0);

        // Vec hasn't allocated yet at this point.

        vec.push('a');
        vec.push('b');
        vec.push('c');
        vec.push('d');

        // Initial allocation of 4 elements, the next push will cause the vector to grow.

        let ptr_prev = vec.as_ptr();

        assert_eq!(vec.capacity(), 4);

        vec.push('e');
        vec.push('f');
        vec.push('g');
        vec.push('h');

        // Because of head-allocation optimization, the vector's backing pointer should not have
        // changed as a result of growing in-place.

        let ptr_new = vec.as_ptr();

        assert_eq!(vec.capacity(), 8);
        assert_eq!(ptr_prev, ptr_new);
        assert_eq!(vec, ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
    }

    /// in-place growth fails for collections which are NOT at the head of the arena.
    #[test]
    fn alloc_collection_grow_in_place_fail() {
        let arena = Arena::new(64).unwrap();
        let mut vec = Vec::new_in(&arena);

        assert_eq!(vec.capacity(), 0);

        // Vec hasn't allocated yet at this point.

        vec.push('a');
        vec.push('b');
        vec.push('c');
        vec.push('d');

        // Initial allocation of 4 elements, the next push will cause the vector to grow.

        let ptr_prev = vec.as_ptr();

        // Box allocation at the head of the arena, now the vector will not be able to grow
        // in-place.
        let _box = Box::new_in(42, &arena);

        assert_eq!(vec.capacity(), 4);

        vec.push('e');
        vec.push('f');
        vec.push('g');
        vec.push('h');

        // Vector is no longer at the head of the arena so it cannot grow in-place: its backing
        // pointer should have updated.

        let ptr_new = vec.as_ptr();

        assert_eq!(vec.capacity(), 8);
        assert_ne!(ptr_prev, ptr_new);
        assert_eq!(vec, ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
    }

    /// A previous collection can still be grown in-place after the head of the arena has been freed.
    #[test]
    fn alloc_collection_grow_in_place_after_free() {
        let arena = Arena::new(64).unwrap();
        let mut vec_1 = Vec::new_in(&arena);

        assert_eq!(vec_1.capacity(), 0);

        vec_1.push('a');
        vec_1.push('b');
        vec_1.push('c');
        vec_1.push('d');

        let ptr_prev_1 = vec_1.as_ptr();

        // `vec_2` takes ownership of the head of the arena
        {
            let mut vec_2 = Vec::new_in(&arena);

            assert_eq!(vec_2.capacity(), 0);

            vec_2.push(1);
            vec_2.push(2);
            vec_2.push(3);
            vec_2.push(4);

            let ptr_prev_2 = vec_2.as_ptr();

            assert_eq!(vec_2.capacity(), 4);

            vec_2.push(5);
            vec_2.push(6);
            vec_2.push(7);
            vec_2.push(8);

            let ptr_new_2 = vec_2.as_ptr();

            assert_eq!(vec_2.capacity(), 8);
            assert_eq!(ptr_prev_2, ptr_new_2);
            assert_eq!(vec_2, [1, 2, 3, 4, 5, 6, 7, 8]);
        }
        // `vec_2` is freed, resetting the head of the arena to `vec_1`

        assert_eq!(vec_1.capacity(), 4);

        vec_1.push('e');
        vec_1.push('f');
        vec_1.push('g');
        vec_1.push('h');

        let ptr_new_1 = vec_1.as_ptr();

        assert_eq!(vec_1.capacity(), 8);
        assert_eq!(ptr_prev_1, ptr_new_1);
        assert_eq!(vec_1, ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
    }

    #[test]
    fn alloc_collection_shrink_in_place_succeed() {
        let arena = Arena::new(64).unwrap();
        let mut vec = Vec::with_capacity_in(8, &arena);

        assert_eq!(vec.capacity(), 8);

        // Vec has already allocated memory due to `with_capacity`

        let ptr_prev = vec.as_ptr();

        vec.push('a');
        vec.push('b');
        vec.push('c');
        vec.push('d');

        // Only 4 element have been pushed, next the vector should shrink down to a capacity of 8.

        vec.shrink_to_fit();

        // Because of head-allocation optimization, the vector's backing pointer should not have
        // changed as a result of shrinking in-place.

        let ptr_new = vec.as_ptr();

        assert_eq!(vec.capacity(), 4);
        assert_eq!(ptr_prev, ptr_new);
        assert_eq!(vec, ['a', 'b', 'c', 'd']);
    }

    #[test]
    fn alloc_collection_shrink_in_place_fail() {
        let arena = Arena::new(64).unwrap();
        let mut vec = Vec::with_capacity_in(8, &arena);

        assert_eq!(vec.capacity(), 8);

        // Vec has already allocated memory due to `with_capacity`

        let ptr_prev = vec.as_ptr();

        vec.push('a');
        vec.push('b');
        vec.push('c');
        vec.push('d');

        // Box allocation at the head of the arena, now the vector will not be able to shrink
        // in-place.
        let _box = Box::new_in(42, &arena);

        // Only 4 element have been pushed, next the vector should shrink down to a capacity of 8.

        vec.shrink_to_fit();

        // Vector is no longer at the head of the arena so it cannot shrink in-place: its backing
        // pointer should have been updated.

        let ptr_new = vec.as_ptr();

        assert_eq!(vec.capacity(), 4);
        assert_ne!(ptr_prev, ptr_new);
        assert_eq!(vec, ['a', 'b', 'c', 'd']);
    }

    #[test]
    fn alloc_collection_shrink_in_place_after_free() {
        let arena = Arena::new(64).unwrap();
        let mut vec_1 = Vec::with_capacity_in(8, &arena);

        assert_eq!(vec_1.capacity(), 8);

        let ptr_prev_1 = vec_1.as_ptr();

        vec_1.push('a');
        vec_1.push('b');
        vec_1.push('c');
        vec_1.push('d');

        // `vec_2` takes ownership of the head of the arena
        {
            let mut vec_2 = Vec::with_capacity_in(8, &arena);

            assert_eq!(vec_2.capacity(), 8);

            let ptr_prev_2 = vec_2.as_ptr();

            vec_2.push(1);
            vec_2.push(2);
            vec_2.push(3);
            vec_2.push(4);

            vec_2.shrink_to_fit();

            let ptr_new_2 = vec_2.as_ptr();

            assert_eq!(vec_2.capacity(), 4);
            assert_eq!(ptr_prev_2, ptr_new_2);
            assert_eq!(vec_2, [1, 2, 3, 4]);
        }
        // `vec_2` is freed, resetting the head of the arena to `vec_1`

        vec_1.shrink_to_fit();

        let ptr_new = vec_1.as_ptr();

        assert_eq!(vec_1.capacity(), 4);
        assert_eq!(ptr_prev_1, ptr_new);
        assert_eq!(vec_1, ['a', 'b', 'c', 'd']);
    }

    #[test]
    fn alloc_grow_zeroed() {
        let arena = Arena::new(64).unwrap();

        let layout_1 = std::alloc::Layout::array::<u8>(4).unwrap();
        let ptr_1 = arena.allocate(layout_1).unwrap().cast::<u8>();

        // Initially allocated data is written to as a slice.

        {
            // SAFETY: `ptr_1` was allocated with `layout_1`, which covers 4 bytes.
            let data = unsafe { std::slice::from_raw_parts_mut(ptr_1.as_ptr(), 4) };

            data[0] = 0;
            data[1] = 1;
            data[2] = 2;
            data[3] = 3;

            assert_eq!(data, [0, 1, 2, 3]);
        }

        let layout_2 = std::alloc::Layout::array::<u8>(8).unwrap();
        // SAFETY: `ptr_1` was allocated with `layout_1`, a valid prefix of `layout_2`.
        let ptr_2 = unsafe { arena.grow_zeroed(ptr_1, layout_1, layout_2).unwrap() };

        // Subsequent calls to `grow_zeroed` should not overwrite past data.

        {
            // SAFETY: `ptr_2` is a valid allocation of at least 8 bytes.
            let data = unsafe { std::slice::from_raw_parts(ptr_2.as_ptr().cast::<u8>(), 8) };

            assert_eq!(data, [0, 1, 2, 3, 0, 0, 0, 0]);
        }
    }

    #[test]
    fn alloc_fail_allocate() {
        let arena = Arena::new(1).unwrap();

        let mut vec = Vec::<u8, _>::new_in(&arena);
        macro_util::assert_matches!(vec.try_reserve(arena.capacity() + 1), Err(_));
    }

    #[test]
    fn alloc_fail_grow() {
        let arena = Arena::new(1).unwrap();

        let mut vec = Vec::new_in(&arena);

        assert_eq!(vec.capacity(), 0);

        // First allocation call is made to `allocate` directly
        vec.push(1);
        vec.push(2);
        vec.push(3);
        vec.push(4);
        // Subsequent allocation calls are made to `grow`

        assert_eq!(vec.capacity(), 4);

        macro_util::assert_matches!(vec.try_reserve(arena.capacity() + 1), Err(_));
    }

    #[test]
    fn alloc_is_empty_all_freed() {
        let arena = Arena::new(64).unwrap();

        assert!(arena.is_empty());

        let layout = std::alloc::Layout::new::<u8>();
        let ptr = arena.allocate(layout).unwrap().cast::<u8>();

        assert!(!arena.is_empty());

        // SAFETY: `ptr` was allocated by the arena with `layout`.
        unsafe { arena.deallocate(ptr, layout) };

        assert!(arena.is_empty());
    }

    #[test]
    fn alloc_is_empty_with_leaks() {
        let arena = Arena::new(64).unwrap();

        let layout = std::alloc::Layout::new::<u8>();
        let (first, second) = (
            arena.allocate(layout).unwrap().cast::<u8>(),
            arena.allocate(layout).unwrap().cast::<u8>(),
        );

        // SAFETY: freeing `first` non-LIFO leaves it outstanding, so the arena never empties
        unsafe { arena.deallocate(first, layout) };
        assert!(!arena.is_empty());

        // SAFETY: `second` is the head allocation, allocated with `layout`.
        unsafe { arena.deallocate(second, layout) };
        assert!(!arena.is_empty());
    }
}

/// A set of formal proofs, used to validate certain `unsafe` guarantees of [`Arena`].
///
/// If you are unfamiliar with formal proving in Rust, the [`kani book`] is a good starting point.
/// These tests also rely on [`bolero`] as the translation layer between `kani` and other harnesses.
/// You can read more about it in the [`bolero book`].
///
/// [`kani book`]: https://model-checking.github.io/kani/
/// [`bolero boo`]: https://camshaft.github.io/bolero/
#[cfg(test)]
mod validate {
    use super::*;

    // We use a type which is different from `u8` in our allocations so as to actually exercise
    // alignment paths. Importantly, with `u16` having a size in bites double that of `u8` and as we
    // create each arena with only MAX_SIZE bytes available, this means that half of the problem
    // space will result in allocations which are too large for the arena, so that proofs still
    // exercise allocation failures.
    //
    // We could have chosen an even larger type, such as `u32`, however the added property of
    // bisecting the problem space is nice if ever we run a harness in fuzzing mode.
    type T = u16;

    const MAX_SIZE: usize = 256;
    const ONES: [T; MAX_SIZE] = [1; MAX_SIZE];
    const ZEROES: [T; MAX_SIZE] = [0; MAX_SIZE];

    /// Validates that for any successful call to [`Arena::allocate`]:
    ///
    /// - The resulting pointer is correctly aligned.
    /// - The resulting pointer is within the bounds of the arena.
    /// - The block of memory returned matches the size of the layout requested.
    /// - Deallocating the same block of memory leaves the arena empty.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_allocate_invariants
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    fn prove_allocate_invariants() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .cloned()
            .for_each(|(reserved, allocate)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);
                let head = arena.head.get();

                assert!(arena.is_empty());

                if let Ok(layout) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr) = arena.allocate(layout)
                {
                    // PROOF: the resulting pointer is correctly aligned.
                    assert!(ptr.cast::<T>().is_aligned());

                    // PROOF: the resulting pointer is within the bounds of the arena.
                    assert!(arena.alloc.as_range().contains(&ptr.addr().get()));

                    // PROOF: the block of memory referenced matches the size of the layout requested.
                    assert_eq!(ptr.len(), allocate * std::mem::size_of::<T>());

                    // SAFETY: `ptr` was previously allocated through `arena` using `layout`.
                    unsafe { arena.deallocate(ptr.cast::<u8>(), layout) };
                } else {
                    // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                    assert_eq!(arena.head.get(), head);
                }

                // PROOF: deallocating the same block of memory leaves the arena empty.
                assert!(arena.is_empty());
            });
    }

    /// Validate that the following properties always hold at the head of the arena:
    ///
    /// - For any successful call to [`Arena::allocate`], the top bytes of the arena point to the
    ///   address of the previous head of the arena.
    ///
    /// - Subsequent calls to [`Arena::allocate`] keep updating the top bytes.
    ///
    /// - For any successful call to [`Arena::deallocate`] which is NOT made at the head of the
    ///   arena, the address the top bytes of the arena point to remains unchanged.
    ///
    /// - For any successful call to [`Arena::deallocate`] which is made at the head of the arena,
    ///   the top bytes of the arena point to the address of the previous head, prior to the
    ///   now-deallocated region of memory.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_head_chain_invariants
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    fn prove_head_chain_invariants() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .cloned()
            .for_each(|(reserved, alloc_1, alloc_2)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);
                let head_1 = arena.head.get();

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(alloc_1)
                    && let Ok(ptr_1) = arena.allocate(layout_1)
                {
                    // PROOF: the top bytes of the arena point to the previous arena head.
                    assert_eq!(arena.head_prev(), head_1);
                    let head_2 = arena.head.get();

                    if let Ok(layout_2) = std::alloc::Layout::array::<T>(alloc_2)
                        && let Ok(ptr_2) = arena.allocate(layout_2)
                    {
                        // PROOF: subsequent allocations keep updating the top bytes.
                        assert_eq!(arena.head_prev(), head_2);

                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`.
                        unsafe { arena.deallocate(ptr_1.cast::<u8>(), layout_1) };

                        // PROOF: deallocating before the head does not update the chain
                        assert_eq!(arena.head_prev(), head_2);

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };

                        // PROOF: deallocating at the head pops back the chain.
                        assert_eq!(arena.head_prev(), head_1);
                    }
                }
            });
    }

    /// Validates that for any successful call to [`Arena::grow`] which is at the head of the arena:
    ///
    /// - The resulting pointer is correctly aligned.
    /// - The resulting pointer is within the bounds of the arena.
    /// - The block of memory returned matches the size of the layout requested.
    /// - The block of memory returned was grown in-place.
    /// - The top bytes of the arena still point to the previous head.
    /// - Deallocating the same block of memory leaves the arena empty.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_grow_invariants_in_place
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    fn prove_grow_invariants_in_place() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .and_then(|(reserved, allocate)| {
                (
                    reserved,
                    allocate,
                    bolero::produce::<usize>().with().bounds(allocate..=MAX_SIZE),
                )
            })
            .cloned()
            .for_each(|(reserved, allocate, grow)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);
                let head_1 = arena.head.get();

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_1) = arena.allocate(layout_1)
                {
                    let head_2 = arena.head.get();

                    if let Ok(layout_2) = std::alloc::Layout::array::<T>(grow)
                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`,
                        // and `layout_2` >= `layout_1`
                        && let Ok(ptr_2) = unsafe { arena.grow(ptr_1.cast::<u8>(), layout_1, layout_2) }
                    {
                        // PROOF: the resulting pointer is correctly aligned.
                        assert!(ptr_2.cast::<T>().is_aligned());

                        // PROOF: the resulting pointer is within the bounds of the arena.
                        assert!(arena.alloc.as_range().contains(&ptr_2.addr().get()));

                        // PROOF: the block of memory returned matches the size of the layout
                        // requested.
                        assert_eq!(ptr_2.len(), grow * std::mem::size_of::<T>());

                        // PROOF: the block of memory returned was grown in-place.
                        assert_eq!(ptr_2.addr(), ptr_1.addr());

                        // PROOF: the top bytes of the arena still point to the previous head.
                        assert_eq!(arena.head_prev(), head_1);

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };
                    } else {
                        // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                        assert_eq!(arena.head.get(), head_2);

                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`.
                        unsafe { arena.deallocate(ptr_1.cast::<u8>(), layout_1) };
                    }
                }

                // PROOF: deallocating the same block of memory leaves the arena empty.
                assert!(arena.is_empty());
            });
    }

    /// Validates that for any successful call to [`Arena::grow`] which isn't made at the head of
    /// the arena:
    ///
    /// - The resulting pointer is correctly aligned.
    /// - The resulting pointer is within the bounds of the arena.
    /// - The block of memory returned matches the size of the layout requested.
    /// - The block of memory returned was not grown in-place.
    /// - The top bytes of the arena point to the previous head.
    /// - Leftover bytes from the previous block of memory are correctly copied over.
    /// - Deallocating all remaining valid blocks of memory does not free the rest of the arena.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_grow_invariants_fallback
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    #[cfg_attr(kani, kani::unwind(257))]
    fn prove_grow_invariants_fallback() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .and_then(|(reserved, allocate)| {
                (
                    reserved,
                    allocate,
                    bolero::produce::<usize>()
                        .with()
                        .bounds(allocate..=MAX_SIZE),
                )
            })
            .cloned()
            .for_each(|(reserved, allocate, grow)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_1) = arena.allocate(layout_1).map(std::ptr::NonNull::cast::<T>)
                    && let Ok(layout_2) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_2) = arena.allocate(layout_2).map(std::ptr::NonNull::cast::<T>)
                {
                    // SAFETY: it is proven in the tests above that `ptr_1` is properly aligned to T
                    // and that it points to a region of memory which is valid for
                    // `allocate * size_of::<T>` bytes, which is exactly the number of bytes read
                    // from `ONES`.
                    unsafe {
                        std::ptr::copy_nonoverlapping(ONES.as_ptr(), ptr_1.as_ptr(), allocate);
                    };

                    let head_2 = arena.head.get();

                    if let Ok(layout_3) = std::alloc::Layout::array::<T>(grow)
                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`,
                        // and `layout_3` >= `layout_1`
                        && let Ok(ptr_3) = unsafe { arena.grow(ptr_1.cast::<u8>(), layout_1, layout_3) }
                    {
                        // PROOF: the resulting pointer is correctly aligned.
                        assert!(ptr_3.cast::<T>().is_aligned());

                        // PROOF: the resulting pointer is within the bounds of the arena.
                        assert!(arena.alloc.as_range().contains(&ptr_3.addr().get()));

                        // PROOF: the block of memory returned matches the size of the layout
                        // requested.
                        assert_eq!(ptr_3.len(), grow * std::mem::size_of::<T>());

                        // PROOF: the block of memory returned was not grown in-place.
                        assert_ne!(ptr_3.addr(), ptr_1.addr());

                        // PROOF: the top bytes of the arena point to the previous head.
                        assert_eq!(arena.head_prev(), head_2);

                        // SAFETY: `ptr_3` is allocated by `grow`, which is proven in the tests
                        // above to allocate a valid block of memory over `grow` bytes, where
                        // `grow >= allocate`.
                        let slice =
                            unsafe { std::slice::from_raw_parts(ptr_3.as_ptr().cast::<T>(), grow) };

                        // PROOF: leftover bytes from the previous block of memory are correctly
                        // copied over.
                        assert_eq!(&slice[..allocate], &ONES[..allocate]);

                        // SAFETY: `ptr_3` was previously allocated through `arena` using `layout_3`.
                        unsafe { arena.deallocate(ptr_3.cast::<u8>(), layout_3) };

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };

                        // PROOF: deallocating all remaining valid blocks of memory does not free
                        // the rest of the arena.
                        assert!(!arena.is_empty());
                    } else {
                        // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                        assert_eq!(arena.head.get(), head_2);
                    }
                }
            });
    }

    /// Validates that for any successful call to [`Arena::grow_zeroed`]:
    ///
    /// - Bytes which were part of the previous allocated block of memory are left untouched.
    /// - Leftover bytes after the previously allocated block of memory are zeroed.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_grow_zeroed_invariants
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    #[cfg_attr(kani, kani::unwind(257))]
    fn prove_grow_zeroed_invariants() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .and_then(|(reserved, allocate)| {
                (
                    reserved,
                    allocate,
                    bolero::produce::<usize>()
                        .with()
                        .bounds(allocate..=MAX_SIZE),
                )
            })
            .cloned()
            .for_each(|(reserved, allocate, grow)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_1) = arena.allocate(layout_1).map(std::ptr::NonNull::cast::<T>)
                {
                    // SAFETY: it is proven in the tests above that `ptr_1` is properly aligned to T
                    // and that it points to a region of memory which is valid for
                    // `allocate * size_of::<T>` bytes, which is exactly the number of bytes read
                    // from `ONES`.
                    unsafe {
                        std::ptr::copy_nonoverlapping(ONES.as_ptr(), ptr_1.as_ptr(), allocate);
                    };

                    let head = arena.head.get();

                    if let Ok(layout_2) = std::alloc::Layout::array::<T>(grow)
                        && let Ok(ptr_2) =
                            // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`,
                            // where `layout_2` >= `layout_1`
                            unsafe {
                                arena.grow_zeroed(ptr_1.cast::<u8>(), layout_1, layout_2)
                            }
                    {
                        // SAFETY: `ptr_2` is allocated by `grow_zeroed` using `grow`, which is proven
                        // to allocate a valid available block of memory in the tests above.
                        let slice =
                            unsafe { std::slice::from_raw_parts(ptr_2.as_ptr().cast::<T>(), grow) };

                        // PROOF: bytes which were part of the previous allocated block of memory
                        // are left untouched.
                        assert_eq!(&slice[..allocate], &ONES[..allocate]);

                        // PROOF: leftover bytes after the previously allocated block of memory are
                        // zeroed.
                        assert_eq!(&slice[allocate..], &ZEROES[allocate..grow]);

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };
                    } else {
                        // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                        assert_eq!(arena.head.get(), head);

                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`.
                        unsafe { arena.deallocate(ptr_1.cast::<u8>(), layout_1) };
                    }
                }

                assert!(arena.is_empty());
            });
    }

    /// Validates that for any successful call to [`Arena::shrink`] which is at the head of the arena:
    ///
    /// - The resulting pointer is correctly aligned.
    /// - The resulting pointer is within the bounds of the arena.
    /// - The block of memory returned matches the size of the layout requested.
    /// - The block of memory returned was shrunk in-place.
    /// - The top bytes of the arena still point to the previous head.
    /// - Deallocating the same block of memory leaves the arena empty.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_shrink_invariants_in_place
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    fn prove_shrink_invariants_in_place() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .and_then(|(reserved, allocate)| {
                (
                    reserved,
                    allocate,
                    bolero::produce::<usize>().with().bounds(..=allocate),
                )
            })
            .cloned()
            .for_each(|(reserved, allocate, shrink)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);
                let head_1 = arena.head.get();

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_1) = arena.allocate(layout_1)
                {
                    let head_2 = arena.head.get();

                    if let Ok(layout_2) = std::alloc::Layout::array::<T>(shrink)
                        && let Ok(ptr_2) =
                            // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`,
                            // and `layout_2` <= `layout_1`
                            unsafe { arena.shrink(ptr_1.cast::<u8>(), layout_1, layout_2) }
                    {
                        // PROOF: the resulting pointer is correctly aligned.
                        assert!(ptr_2.cast::<T>().is_aligned());

                        // PROOF: the resulting pointer is within the bounds of the arena.
                        assert!(arena.alloc.as_range().contains(&ptr_2.addr().get()));

                        // PROOF: the block of memory returned matches the size of the layout
                        // requested.
                        assert_eq!(ptr_2.len(), shrink * std::mem::size_of::<T>());

                        // PROOF: the block of memory returned was shrunk in-place.
                        assert_eq!(ptr_2.addr(), ptr_1.addr());

                        // PROOF: the top bytes of the arena still point to the previous head.
                        assert_eq!(arena.head_prev(), head_1);

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };
                    } else {
                        // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                        assert_eq!(arena.head.get(), head_2);

                        // SAFETY: `ptr_1` was previously allocated through `arena` using `layout_1`.
                        unsafe { arena.deallocate(ptr_1.cast::<u8>(), layout_1) };
                    }
                }

                // PROOF: deallocating the same block of memory leaves the arena empty.
                assert!(arena.is_empty());
            });
    }

    /// Validates that for any successful call to [`Arena::shrink`] which isn't made at the head of
    /// the arena:
    ///
    /// - The resulting pointer is correctly aligned.
    /// - The resulting pointer is within the bounds of the arena.
    /// - The block of memory returned matches the size of the layout requested.
    /// - The block of memory returned was not shrunk in-place.
    /// - The top bytes of the arena point to the previous head.
    /// - Leftover bytes from the previous block of memory are correctly copied over.
    /// - Deallocating all remaining valid blocks of memory does not free the rest of the arena.
    ///
    /// And that any unsuccessful call leaves the state of the arena unchanged.
    ///
    /// # Kani
    ///
    /// ```bash
    /// cargo kani --tests --harness prove_shrink_invariants_fallback
    /// ```
    #[test]
    #[cfg_attr(kani, kani::proof)]
    #[cfg_attr(kani, kani::unwind(257))]
    fn prove_shrink_invariants_fallback() {
        let generator = (
            bolero::produce::<usize>().with().bounds(1..=MAX_SIZE),
            bolero::produce::<usize>().with().bounds(..=MAX_SIZE),
        );

        bolero::check!()
            .with_generator(generator)
            .and_then(|(reserved, allocate)| {
                (
                    reserved,
                    allocate,
                    bolero::produce::<usize>().with().bounds(..=allocate),
                )
            })
            .cloned()
            .for_each(|(reserved, allocate, shrink)| {
                let mut backing: [u8; MAX_SIZE] = [2; MAX_SIZE];
                let arena = Arena::new_in(&mut backing[..reserved]);

                assert!(arena.is_empty());

                if let Ok(layout_1) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_1) = arena.allocate(layout_1).map(std::ptr::NonNull::cast::<T>)
                    && let Ok(layout_2) = std::alloc::Layout::array::<T>(allocate)
                    && let Ok(ptr_2) = arena.allocate(layout_2).map(std::ptr::NonNull::cast::<T>)
                {
                    // SAFETY: it is proven in the tests above that `ptr_1` is properly aligned to T
                    // and that it points to a region of memory which is valid for
                    // `allocate * size_of::<T>` bytes, which is exactly the number of bytes read
                    // from `ONES`.
                    unsafe {
                        std::ptr::copy_nonoverlapping(ONES.as_ptr(), ptr_1.as_ptr(), allocate);
                    };

                    let head_2 = arena.head.get();

                    if let Ok(layout_3) = std::alloc::Layout::array::<T>(shrink)
                        && let Ok(ptr_3) =
                            // SAFETY: `ptr_1` was previously allocated through `arena` using
                            // `layout_1`, and `layout_3` <= `layout_1`
                            unsafe { arena.shrink(ptr_1.cast::<u8>(), layout_1, layout_3) }
                    {
                        // PROOF: the resulting pointer is correctly aligned.
                        assert!(ptr_3.cast::<T>().is_aligned());

                        // PROOF: the resulting pointer is within the bounds of the arena.
                        assert!(arena.alloc.as_range().contains(&ptr_3.addr().get()));

                        // PROOF: the block of memory returned matches the size of the layout
                        // requested.
                        assert_eq!(ptr_3.len(), shrink * std::mem::size_of::<T>());

                        // PROOF: the block of memory returned was not shrunk in-place.
                        assert_ne!(ptr_3.addr(), ptr_1.addr());

                        // PROOF: the top bytes of the arena point to the previous head.
                        assert_eq!(arena.head_prev(), head_2);

                        // SAFETY: `ptr_3` is allocated by `shrink`, which is proven in the tests
                        // above to allocate a valid block of memory over `shrink` bytes.
                        let slice = unsafe {
                            std::slice::from_raw_parts(ptr_3.as_ptr().cast::<T>(), shrink)
                        };

                        // PROOF: leftover bytes from the previous block of memory are correctly
                        // copied over.
                        assert_eq!(&slice[..shrink], &ONES[..shrink]);

                        // SAFETY: `ptr_3` was previously allocated through `arena` using `layout_3`.
                        unsafe { arena.deallocate(ptr_3.cast::<u8>(), layout_3) };

                        // SAFETY: `ptr_2` was previously allocated through `arena` using `layout_2`.
                        unsafe { arena.deallocate(ptr_2.cast::<u8>(), layout_2) };

                        // PROOF: deallocating all remaining valid blocks of memory does not free
                        // the rest of the arena.
                        assert!(!arena.is_empty());
                    } else {
                        // PROOF: any unsuccessful call leaves the state of the arena unchanged.
                        assert_eq!(arena.head.get(), head_2);
                    }
                }
            });
    }
}
