# filament-walk

[![Discord](https://img.shields.io/badge/Discord-Join%20us-5865F2?logo=discord&logoColor=white)](https://discord.gg/k8DVhuYBR2)
[![Filament](https://img.shields.io/badge/Filament-Specification%20Language-1F6FEB)](https://github.com/agent-ix/filament-spec-language)

`filament-walk` is a small `no_std` Rust toolkit for traversing deeply nested
structures. It keeps its own stack of frames on the heap, so native stack use is
constant at any depth.

You supply handlers for entering and leaving a node, and the toolkit runs the
traversal in a loop. It also computes bottom-up results over an arena of nodes
without a stack. The Filament tools use it on deeply nested input, such as an
expression with 100,000 nested operators.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.svg">
  <img alt="Native recursion keeps one call frame per level of the input, so a 100,000-level tree overflows a 512 KiB stack. filament-walk keeps one typed frame per level on a heap stack and runs enter and exit callbacks from a loop, so native stack use stays constant." src="docs/images/hero-light.svg">
</picture>

> **Status: public prerelease.** The API is still changing and the crate is not
> published (`publish = false`); depend on it by git. Expect breaking changes.

## Usage

The doc-test in [`src/lib.rs`](src/lib.rs) counts
the nodes of a tree held as lists of child indexes, then stops early at a named
node:

```rust
use core::ops::ControlFlow;
use filament_walk::{walk, Children, Walk};

struct Tree(Vec<Vec<usize>>);

struct Count<'a> {
    tree: &'a Tree,
    entered: usize,
    stop_at: Option<usize>,
}

impl Walk for Count<'_> {
    type Node = usize;
    type Frame = usize;
    type Stop = &'static str;

    fn enter(
        &mut self,
        node: usize,
        children: &mut Children<'_, usize>,
    ) -> ControlFlow<&'static str, usize> {
        if self.stop_at == Some(node) {
            return ControlFlow::Break("found");
        }
        self.entered += 1;
        children.extend(self.tree.0[node].iter().copied());
        ControlFlow::Continue(node)
    }

    fn exit(&mut self, _frame: usize) -> ControlFlow<&'static str> {
        ControlFlow::Continue(())
    }
}

let tree = Tree(vec![vec![1, 2], vec![], vec![3], vec![]]);
let mut count = Count { tree: &tree, entered: 0, stop_at: None };
assert_eq!(walk(&mut count, 0), ControlFlow::Continue(()));
assert_eq!(count.entered, 4);

let mut find = Count { tree: &tree, entered: 0, stop_at: Some(2) };
assert_eq!(walk(&mut find, 0), ControlFlow::Break("found"));
```

## Walk order

You implement the `Walk` trait, which declares three types and two callbacks:

- `Node` is the handle of a node to visit (a reference or an index), `Frame` is
  what you keep for a node between entering and leaving it, and `Stop` is the
  value you return to end the walk early.
- `enter` is called once per node, before any of its children. It names the
  children to visit by pushing them onto `children`, and returns the node's
  frame.
- `exit` is called once per node, after every child has been exited, and gets
  that same frame back.

`walk` visits each child and its whole subtree before the next child. On any
path from the root to a leaf, exits come in the reverse order of the enters.
Returning `ControlFlow::Break` from either callback ends the walk at once:
`walk` returns that value, no callback runs after it, and children already named
are dropped.

The figure shows the walk from the example above. The heap stack holds one
frame for each node entered but not yet exited, plus one entry for each child
named but not yet entered. Its size follows the nodes the walk names and is
independent of call depth.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/order-dark.svg">
  <img alt="A walk of the tree where node 0 has children 1 and 2 and node 2 has child 3 enters 0, 1, 2, 3 and exits 1, 3, 2, 0: each node is entered before its children and exited after all of them. The heap stack holds at most three tasks." src="docs/images/order-light.svg">
</picture>

The step and stack-size trace in this figure is the trace of the example above, typed into `docs/images/figures.json` (`order` figure) because no producer emits it; it is a documented exception to FR-010 tracked by IXD-57 and must be updated with the example.

A walk over several kinds of node, such as expressions that hold types and types
that hold expressions, declares an enum for `Node` and one for `Frame`, with a
variant per kind, so each level carries a frame of its own kind.

## Metered memory

A caller that budgets memory runs `walk_reserved(&mut walker, root, &mut reservation)`.
Before each growth of the walk's two heap lists (the task stack and the list
`Children` fills), it calls `Reservation::reserve(bytes)` once, with the full
new capacity in bytes: element size times new capacity. Lists grow by
doubling from a minimum of four, to exactly that capacity, so the bytes asked
are the bytes requested from the allocator. If the reservation returns
`Denied`, the walk returns `Err(Refusal::Denied { requested })` and does
nothing more: the refused growth allocates nothing, no callback runs after
it, and the lists are dropped. A refusal found inside `enter` takes
precedence over the `ControlFlow` that `enter` returns.

The walk cannot interrupt an `enter` that is running: it finishes, and its
`Break` is discarded. An `enter` that charges or allocates for itself after
naming children checks `Children::refused()`, or names children with
`Children::try_push`, which returns the `Refusal`, and stops its own work.
`extend` stops pulling nodes once a push is refused.

A reservation that admits exactly the total a complete walk charges gives the
same visit order as `walk`; any smaller total is refused. `walk` is
`walk_reserved` with a reservation that admits everything, so there is one
implementation. `Reservation` has the shape, unit and growth policy of
`quire-canonical`'s, so one caller type can implement both; it is declared here
because this crate takes no dependency.

## Bottom-up arena

When a result depends only on a node's children, no stack is needed. An
`Arena<T>` is one vector in which every node is stored after its children.
`Arena::push` returns a typed `Id<T>`, and a parent can only be built from ids
that already exist, so children always sit at lower positions. `Arena::bottom_up`
then computes one result per node in a single forward loop; each node reads its
children's finished results through `Results::get`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/arena-dark.svg">
  <img alt="An Arena stores each node after its children, so a node's children always have lower positions. Arena::bottom_up visits the nodes once, in order, and each node reads its children's finished results: no stack and no recursion." src="docs/images/arena-light.svg">
</picture>

The arena has two properties:

- `Clone`, `PartialEq`, `Debug` and drop all run over the flat vector, so none
  of them recurse in proportion to depth.
- Each arena has its own token and every `Id` carries it. `Arena::get`,
  `Results::get` and `Computed::get` return `None` for an id from another
  arena, a clone included, so an id never reads a node of another arena.

## Dropping a recursive type

A type that owns values of its own type drops one native frame per level by
default. Call `drop_children` from its `Drop` when the children are held by
value, in a `Box` or in a `Vec`, and `drop_owned` when they are held through a
shared owner such as `Arc`. Both release the nest from a heap stack.

## Reference

| Item | What it is |
| --- | --- |
| `Walk` | The trait you implement: `Node`, `Frame`, `Stop`, `enter`, `exit`. |
| `walk(&mut walker, root)` | Runs a walk depth first; returns `ControlFlow<Stop>`. |
| `walk_reserved(&mut walker, root, &mut reservation)` | As `walk`, asking the reservation before each heap growth; returns `Result<ControlFlow<Stop>, Refusal>`. |
| `Reservation`, `Denied`, `Refusal` | The caller's say over growth: `reserve(bytes) -> Result<(), Denied>`, its refusal, and why a walk stopped growing. |
| `Children` | Passed to `enter`; `push`, `try_push` or `extend` to name children in visiting order, `refused` to see a refused push. |
| `Arena<T>` | Children-first node storage: `push`, `get`, `len`, `is_empty`, `iter`, `bottom_up`. |
| `Id<T>` | Typed, arena-bound handle; `Copy`, `Eq`, `Ord`, `Hash` whatever `T` is. |
| `Results`, `Computed` | The results seen during `bottom_up`, and the finished set (`get`, `len`, `into_vec`). |
| `drop_children(root, take_children)`, `drop_owned(pending, release)` | Drop the values nested under a recursive type without recursion. |

The crate has no dependencies beyond `core` and `alloc`, no cargo features, and
forbids `unsafe` code, so any `no_std` crate can depend on it without feature
unification adding anything else. The tests in [`tests/it`](tests/it) walk
100,000-deep chains and build 100,000-node arenas on a thread with a 512 KiB
stack, and check that the crate has no features and no dependencies.
[`src/proofs.rs`](src/proofs.rs) holds bounded-model-checking harnesses for
[Kani](https://github.com/model-checking/kani).

## Filament ecosystem

`filament-walk` is at the bottom of the Filament dependency graph.
It depends on no other Filament repository. [filament-spec-language](https://github.com/agent-ix/filament-spec-language)
uses it for its deep traversals.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ecosystem-dark.svg">
  <img alt="The Filament repositories. The main chain runs from the standard, filament-specification, to the compiler, filament-spec-language, then filament-contract-ir, filament-contract-codegen and filament-contract-runtime. filament-spec-language also feeds filament-protocol, and filament-contract-ir feeds filament-analyze. filament-observation feeds filament-protocol and filament-mltl. Above the chain, filament-driver runs it, filament-integration tests it and filament-verification plans verification. Below it, shared libraries used throughout: filament-eval, filament-exact, filament-semantic-value, filament-walk, quire-canonical and filament-verification-contracts." src="docs/images/ecosystem-light.svg">
</picture>

## Building and testing

The Makefile provides these gates:

| Command | What it does |
| --- | --- |
| `make test` | `cargo test`, including the 100,000-deep stack-safety tests. |
| `make lint` | Clippy with warnings denied, also for a bare-metal target. |
| `make build-no-std` | Builds for `thumbv7em-none-eabi` to check that nothing from `std` is used. |
| `make kani` | Runs the Kani proof harnesses; needs `cargo-kani`, not part of `ci`. |
| `make ci` | Format check, lint, tests, no-std build, `cargo deny` and docs. |

Run `make ci` locally before opening a pull request.

## Contributing

Contributions need the [CLA](CLA.md). See [CONTRIBUTING.md](CONTRIBUTING.md) and
[AGENTS.md](AGENTS.md).

## License

[AGPL-3.0-or-later](LICENSE).
