// SPDX-License-Identifier: AGPL-3.0-or-later
//! Iterative drop of recursive owned types: [`drop_children`] and
//! [`drop_owned`].

use alloc::vec::Vec;

/// Drop every value nested under `root` from an explicit heap stack.
///
/// Call it from `Drop::drop` of a recursive type. `take_children` moves the
/// nested values of the value it is given onto the list and leaves none
/// behind. Each value is dropped after its children were taken, so its own
/// `Drop` (which calls this function again) finds nothing to walk.
pub fn drop_children<T>(root: &mut T, mut take_children: impl FnMut(&mut T, &mut Vec<T>)) {
    let mut pending = Vec::new();
    take_children(root, &mut pending);
    while let Some(mut value) = pending.pop() {
        take_children(&mut value, &mut pending);
    }
}

/// Drop shared or owned nested values from an explicit heap stack, for a
/// recursive type whose children are held through `Arc` or another owner a
/// walk cannot borrow mutably.
///
/// `pending` holds the first nested values. `release` takes one off the
/// stack and, when it is the last owner, moves that value's own nested
/// values onto it; a value that is still shared is dropped by `release`
/// without descending, since the other owner drops it later.
pub fn drop_owned<T>(mut pending: Vec<T>, mut release: impl FnMut(T, &mut Vec<T>)) {
    while let Some(value) = pending.pop() {
        release(value, &mut pending);
    }
}
