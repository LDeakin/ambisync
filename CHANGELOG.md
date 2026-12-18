# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased](https://github.com/LDeakin/ambisync/compare/v0.1.3...HEAD)

## [0.1.3](https://github.com/LDeakin/ambisync/releases/tag/v0.1.3) - 2026-12-18

### Changed
- `#[ambisync]` accepts non-async free functions, deriving the sync variant through renames and substitutions only; `#[ambisync::test]` still requires `async fn`
- An `async(declaration { ... })` function must match its source's asyncness, rather than always being `async fn`

## [0.1.2](https://github.com/LDeakin/ambisync/releases/tag/v0.1.2) - 2026-12-04

### Added
- `#[ambisync]` on a `use` item imports the names the tables rename once per variant, and other names once for both
- Crate-wide defaults from a `defaults` string in `[package.metadata.ambisync]` of `Cargo.toml`, applied beneath scope and item options
- `sync(drop_bounds(...))` removes trait bounds (e.g. `MaybeSend`) from the generic parameters, where clauses, supertraits and associated types of the sync variant; explicit `#[sync_bounds(...)]` overrides are kept
- `async(flavor = async_trait(path = ...))` emits another attribute macro path in place of `async_trait::async_trait`, such as a re-export or a wrapper with its own `Send` policy
- The std async closure traits (`AsyncFn`, `AsyncFnMut`, `AsyncFnOnce`) map to the closure traits (`Fn`, `FnMut`, `FnOnce`) in the sync variant without a `types(...)` entry, ahead of patterns; an exact entry overrides this

### Changed
- A fn named as a value follows `fns(...)` renames: through any entry when its path is qualified (`.map(Self::async_convert)`), and only through exact entries when it is a bare identifier, which is usually a local

### Fixed
- Calls with a turbofish on a path (`Self::async_get::<T>()`, `async_parse::<T>()`) are renamed, as method calls and calls in macro bodies already were
- Fn renames now apply to doc mentions after `::` (`[`Self::async_read`]` → `[`Self::read`]`), as they do to calls

## [0.1.1](https://github.com/LDeakin/ambisync/releases/tag/v0.1.1) - 2026-11-24

### Added
- `#[ambisync::paired]` now accepts `impl` blocks (trait and inherent) in addition to traits
- `#[ambisync::paired]` now supports `#[sync_only]` / `#[async_only]` on async methods
- Add trusted publishing
- Reject traits and impls already expanded by a hand-written `#[async_trait]` above the ambisync attribute, which silently derived no sync methods
- `#[sync_const]` makes the sync variant of a function or method `const`, which an `async fn` cannot be
- `#[sync_only]` / `#[async_only]` on a generic parameter keep it, and the where-clause predicates bounding it, in one variant only

### Changed
- Trait and impl methods that no `fns(...)` entry matches keep their names when the sync trait or impl is distinct from the async one, instead of failing to expand
- Clarify the error for a method whose sync name cannot be derived, suggesting `#[sync_name(...)]`

### Fixed
- Pattern entries no longer rename prose words in doc comments (`types("Async{}")` turned "Asynchronously" into "hronously"); they now apply only inside code spans and link text
- A closure returning an async block (`|| async { ... }`) is derived as a closure with that block as its body, rather than one calling a closure, which `clippy::redundant_closure_call` rejected

## [0.1.0](https://github.com/LDeakin/ambisync/releases/tag/v0.1.0) - 2026-07-21

### Added
- `#[ambisync]`: emit an async and a mechanically derived sync variant of an async-written `fn`, `trait`, `impl`, `struct`, or `enum`.
- `#[ambisync::test]`: emit a sync `#[test]` and a cfg-gated async test from one async-written test fn.
- `#[ambisync::scope]` / `ambisync::scoped!`: shared defaults for inline and file modules.
- `sync(types(...))` / `sync(fns(...))` rename tables: exact `A => B` entries and string-literal pattern entries (`types("Async{}")`, `fns("{}_async", "create_async_{} => create_{}")`) that both name the annotated items and rename matching types/calls/doc mentions, with exact entries taking precedence over patterns.
- Marker macros `alt!`, `sync_only!`, `async_only!` and the `#[sync_only]` / `#[async_only]` / `#[sync_attr(...)]` / `#[async_attr(...)]` helper attributes for divergent code.
- `#[sync_bounds(...)]` / `#[async_bounds(...)]` helper attributes for variant-specific generic type parameter bounds, including empty overrides that remove all bounds.
- `#[sync_name(...)]` for assigning an exact sync name to an individual trait or impl method, including non-async methods in an async API; calls follow the override automatically.
- Best-effort macro-body rewriting also renames turbofish call spellings (`name::<T>(...)`), not just `name(...)`.
- Add `#[sync_signature(fn ...)]` for trait and impl methods whose sync signature cannot be mechanically derived from the async signature
- Add `#[ambisync::paired]` for deriving synchronous siblings of async methods that coexist in one mixed trait
