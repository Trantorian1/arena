#![allow(missing_docs)]
#![allow(clippy::unwrap_used)]

#[cfg(not(feature = "nightly"))]
use allocator_api2::vec::Vec;
#[cfg(feature = "nightly")]
use std::vec::Vec;

use arena_static::Arena;

#[test]
fn main() {
    // The block of memory reserved by the arena is rounded up to the nearest OS
    // page size. In this case, the arena will reserve enough memory for AT
    // LEAST sixteen characters, but this will likely be much more.
    let arena = Arena::new(std::mem::size_of::<char>() * 16).unwrap();

    // Vectors allocate lazily on first push, so no memory has been requested
    // from the arena just yet.
    let mut vec_1 = Vec::new_in(&arena);

    // Vectors default to allocating memory for 4 elements on first push and
    // will double their capacity on each subsequent reallocation.
    vec_1.push('a');
    vec_1.push('b');
    vec_1.push('c');
    vec_1.push('d');

    let ptr = vec_1.as_ptr();

    assert_eq!(vec_1.capacity(), 4);
    assert_eq!(vec_1.capacity(), vec_1.len());

    // Now that the vector has exhausted its capacity, it will attempt to
    // reallocate more memory. Since `vec_1` is currently at the head of the
    // arena, this can be done in-place.
    vec_1.push('e');
    vec_1.push('f');
    vec_1.push('g');
    vec_1.push('h');

    assert_eq!(vec_1.capacity(), 8);
    assert_eq!(vec_1.capacity(), vec_1.len());

    {
        let mut vec_2 = Vec::new_in(&arena);

        // Oh no, a new vector! `vec_1` is no longer at the head of the arena:
        // if we try and push to it now, the arena will be unable to grow it
        // in-place and will have to allocate a new block of memory for it,
        // copying over its previous contents in the process. We want to avoid
        // this as much as possible as it will lead to memory which the arena
        // cannot reclaim in the future, causing leakage.
        vec_2.push(1);
        vec_2.push(2);

        // `vec_2` is dropped at the end of this scope. Since it was at the head
        // of the arena that portion of memory is able to be reclaimed.
    }

    // After `vec_2` has been dropped, `vec_1` is back at the head of the arena.
    // The following push and subsequent reallocation of the vector's backing
    // memory will once again be in-place.
    vec_1.push('i');
    vec_1.push('j');
    vec_1.push('k');
    vec_1.push('l');

    assert_eq!(vec_1.capacity(), 16);

    // If we assert on the pointer address of `vec_1`, we will notice that it
    // has not change since its first allocation. This confirms that `vec_1` was
    // indeed grown in-place on each reallocation.
    assert_eq!(vec_1.as_ptr(), ptr);

    // Freeing `vec_1` will push back the head of the arena once more. Now the
    // arena is empty and all available memory has been reclaimed.
    drop(vec_1);

    assert!(arena.is_empty());
}
