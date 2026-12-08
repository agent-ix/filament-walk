// SPDX-License-Identifier: AGPL-3.0-or-later
//! TC-898 step 11 (FR-356-AC-8): `drop_children` and `drop_owned` drop deep
//! nests on a small stack, each value exactly once.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use filament_walk::{drop_children, drop_owned};
use ix_trace_rs::trace;

const DEPTH: usize = 1_000_000;

/// Run `run` on a 512 KiB thread, the stack FR-356 names. A recursive drop
/// of these nests needs far more.
fn on_a_small_stack(run: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(run)
        .expect("the thread starts")
        .join()
        .expect("the drop does not overflow the stack");
}

/// A tree whose only nesting is an owned child list.
struct Tree {
    children: Vec<Tree>,
    drops: &'static AtomicUsize,
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::Relaxed);
        drop_children(self, |tree, out| out.append(&mut tree.children));
    }
}

fn leaf(drops: &'static AtomicUsize) -> Tree {
    Tree {
        children: Vec::new(),
        drops,
    }
}

#[trace("TC-898", "FR-356-AC-8")]
#[test]
fn a_deep_chain_drops_once_each() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    on_a_small_stack(|| {
        let mut tree = leaf(&DROPS);
        for _ in 1..DEPTH {
            tree = Tree {
                children: vec![tree],
                drops: &DROPS,
            };
        }
        drop(tree);
    });
    assert_eq!(DROPS.load(Ordering::Relaxed), DEPTH);
}

#[trace("TC-898", "FR-356-AC-8")]
#[test]
fn a_deep_tree_with_siblings_drops_once_each() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    on_a_small_stack(|| {
        let mut tree = leaf(&DROPS);
        for _ in 0..DEPTH / 2 {
            tree = Tree {
                children: vec![leaf(&DROPS), tree],
                drops: &DROPS,
            };
        }
        drop(tree);
    });
    assert_eq!(DROPS.load(Ordering::Relaxed), 1 + 2 * (DEPTH / 2));
}

/// A chain whose links are shared owners.
struct Link {
    next: Option<Arc<Link>>,
    drops: &'static AtomicUsize,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::Relaxed);
        let pending: Vec<_> = self.next.take().into_iter().collect();
        drop_owned(pending, |link, pending| {
            if let Ok(mut owned) = Arc::try_unwrap(link) {
                pending.extend(owned.next.take());
            }
        });
    }
}

#[trace("TC-898", "FR-356-AC-8")]
#[test]
fn a_deep_arc_chain_drops_once_each_and_keeps_a_held_link() {
    /// Links under the one a second owner holds, that link included.
    const HELD: usize = 1_000;
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    on_a_small_stack(|| {
        let link = |next| {
            Arc::new(Link {
                next,
                drops: &DROPS,
            })
        };
        let mut held = link(None);
        for _ in 1..HELD {
            held = link(Some(held));
        }
        let mut head = Arc::clone(&held);
        for _ in HELD..DEPTH {
            head = link(Some(head));
        }
        drop(head);
        assert_eq!(DROPS.load(Ordering::Relaxed), DEPTH - HELD);
        drop(held);
    });
    assert_eq!(DROPS.load(Ordering::Relaxed), DEPTH);
}
