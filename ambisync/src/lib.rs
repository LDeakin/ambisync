//! Write the async form once; [`macro@ambisync`] derives the sync variant mechanically.
//!
//! Libraries that ship both sync and async APIs maintain parallel code paths.
//! These paths are identical except for `.await` points, item names (for example, `read` / `async_read` and `Store` / `AsyncStore`), test attributes, and feature gates.
//! `ambisync` collapses each such pair into a single async-written item:
//!
//! ```
//! struct Store(u32);
//! struct AsyncStore(u32);
//! impl Store { fn get(&self) -> u32 { self.0 } }
//! impl AsyncStore { async fn get(&self) -> u32 { self.0 } }
//!
//! #[ambisync::ambisync(
//!     sync(name = "read", types(AsyncStore => Store)),
//!     async(feature = "async"),
//! )]
//! async fn async_read(store: &AsyncStore) -> u32 {
//!     store.get().await
//! }
//!
//! // Emits `async_read` as written under #[cfg(feature = "async")], plus:
//! //   fn read(store: &Store) -> u32 { store.get() }
//! # assert_eq!(read(&Store(1)), 1);
//! ```
//!
//! # How it works
//!
//! Write the annotated item in async form, using async types, async bodies, and `.await`.
//! The source is therefore real, compilable async code that rust-analyzer and rustfmt understand.
//! `#[ambisync]` clones the item and runs a syntactic rewriter once per variant:
//!
//! - **async variant**: the source as written.
//!   Helper attributes are removed and markers are resolved.
//! - **sync variant**: derived mechanically:
//!   - `async fn` → `fn`, and every `.await` is stripped.
//!   - `async { ... }` / `async move { ... }` blocks become immediately invoked closures.
//!     The transformation preserves the block's `return`/`?` boundary and `move` captures.
//!   - Async closures become ordinary closures, and a closure returning an async block (`|| async { ... }`) becomes a closure with that block as its body.
//!   - Names, type references and calls are all mapped through `sync(name = ...)` and the
//!     `sync(fns(...))` / `sync(types(...))` rename tables.
//!
//! Naming is **always explicit**.
//! No `async_` prefix or other convention is assumed.
//! Use an exact name (`sync(name = "read")`) or the two rename tables: `fns(...)` for the fn namespace (functions, methods, calls) and `types(...)` for the type namespace (types, traits).
//! Entries are exact mappings (`async_read => read`, `AsyncStore => Store`) or string-literal patterns.
//! A pattern names the async spelling and the `{}` capture is the sync name: `fns("async_{}")` maps `async_read` to `read`.
//! The arrow form maps the `{}` stem into a different sync spelling.
//! For example, `fns("async_{} => sync_{}")` maps `async_read` to `sync_read`.
//! Similarly, `types("Async{} => Sync{}")` maps `AsyncClient` to `SyncClient`.
//! `fns("{} => {}_blocking")` adds an affix that the async spelling never had.
//! The short form is sugar for `"... => {}"`.
//! One table drives everything: the entry that names the annotated item also renames matching references — types, calls, paths, and doc mentions — in the sync expansion.
//!
//! The attribute always runs and emits the `#[cfg(feature = ...)]` gates itself — never wrap it in `cfg_attr` — so the expansion stays correct whether both, either, or neither variant is feature-gated.
//!
//! # Options
//!
//! | Option | `sync(...)` | `async(...)` | Effect |
//! |---|:-:|:-:|---|
//! | `feature = "..."` | ✓ | ✓ | cfg-gate the variant |
//! | `name = "..."` | ✓ | ✓ | exact output item name |
//! | `doc = "..."` / `attr = #[...]` | ✓ | ✓ | variant-specific docs and item attributes |
//! | `test_attr = #[...]` | ✓ | ✓ | test attribute (defaults `#[test]` / `#[tokio::test]`) |
//! | `declaration { ... }` | ✓ | ✓ | complete outer declaration for the variant |
//! | `types(A => B, ...)` | ✓ | — | type-namespace rename table: names the annotated type/trait and substitutes type references (token-level, generic-aware; paths may be module-qualified, `mod_x::A => mod_y::B`) |
//! | `types("Async{}", ...)` | ✓ | — | pattern entry: covers every matching type ident (`AsyncStore` → `Store`) |
//! | `fns(f => g, ...)` | ✓ | — | fn-namespace rename table: names the annotated fn/methods and renames calls (the `.await` lives in the source) |
//! | `fns("{}_async", ...)` | ✓ | — | pattern entry: covers every matching fn name (`read_async` → `read`) |
//! | `#[sync_name(name)]` | ✓ | — | exact sync name for one trait/impl method, including a non-async method in an async API |
//! | `#[sync_signature(fn ...)]` | ✓ | — | complete verbatim sync signature for one trait/impl method; the body remains shared |
//! | `#[sync_attr(...)]` / `#[async_attr(...)]` | ✓ | ✓ | apply an attribute to one variant only (on items, members, fields, or enum variants) |
//! | `#[sync_bounds(...)]` / `#[async_bounds(...)]` | ✓ | ✓ | replace a generic type parameter's bounds for one variant; an empty list removes all bounds |
//! | `drop_bounds(Trait, ...)` | ✓ | — | remove these trait bounds from generic parameters, where clauses, supertraits and associated types |
//! | `#[sync_only]` / `#[async_only]` | ✓ | ✓ | keep a struct field, enum variant, trait/impl member (including `#[ambisync::paired]` async methods), or generic parameter (and its where-clause predicates) in one variant only |
//! | `#[sync_const]` | ✓ | — | make the sync variant of a function or method `const` |
//! | `flavor = async_fn \| async_trait` | — | ✓ | async trait/impl emission style |
//! | `flavor = async_trait(path = ...)` | — | ✓ | `async_trait` flavor through another attribute macro path (default `async_trait::async_trait`) |
//! | `send = true \| false \| cfg(...)` | — | ✓ | with `async_trait`: `Send`-ness of the emission (default `Send`) |
//!
//! `types` and `fns` are sync-only because they describe how to rewrite the async-written source; the async expansion uses it verbatim.
//!
//! A pattern matches whole identifiers only: a bare type name, the leading segment of a path (`AsyncStore::new`), a fn/method name at its declaration or a call site, or the corresponding doc-text mentions inside code spans and link text.
//! Calls are renamed with or without a turbofish (`helpers::async_parse::<u32>(...)`).
//! A fn named as a value is renamed when its path is qualified (`.map(Self::async_convert)`); a bare identifier in value position is usually a local, so only exact `fns(...)` entries rename it.
//! Exact entries always win over patterns; among patterns, the first match wins.
//! An identity entry (`fns(async_probe => async_probe)`) therefore pins a name that a pattern would otherwise rewrite.
//!
//! The std async closure traits `AsyncFn`, `AsyncFnMut` and `AsyncFnOnce` map to `Fn`, `FnMut` and `FnOnce` without an entry, ahead of patterns, so `types("Async{} => Sync{}")` does not turn them into `SyncFnOnce`.
//!
//! # Item coverage
//!
//! `#[ambisync]` applies to `fn`, `trait`, `impl` (inherent and trait impls), `struct`, `enum`, and `use`.
//!
//! - **Functions**: A free function may also be a plain `fn`, e.g. one that builds async values rather than awaiting them.
//!   Its sync variant is renamed and substituted in the same way, and its body gets the same rewrite as an `async fn` body.
//!   `#[ambisync::test]` still requires `async fn`.
//!
//!   ```
//!   # use std::{future::Future, pin::Pin};
//!   # trait Reader { fn read(&self) -> u32; }
//!   # trait AsyncReader { fn read(&self) -> Pin<Box<dyn Future<Output = u32> + '_>>; }
//!   # struct File; struct AsyncFile;
//!   # impl Reader for File { fn read(&self) -> u32 { 1 } }
//!   # impl AsyncReader for AsyncFile {
//!   #     fn read(&self) -> Pin<Box<dyn Future<Output = u32> + '_>> { Box::pin(async { 1 }) }
//!   # }
//!   #[ambisync::ambisync(sync(fns("async_{}"), types("Async{}")))]
//!   fn async_open() -> Box<dyn AsyncReader> {
//!       Box::new(AsyncFile)
//!   }
//!
//!   // Also emits:
//!   //   fn open() -> Box<dyn Reader> { Box::new(File) }
//!   # assert_eq!(open().read(), 1);
//!   ```
//! - **Traits**: Rename the trait via `name`/`types(...)` and methods via `fns(...)`.
//!   Methods that no `fns(...)` entry matches keep their names, as the sync and async traits are distinct.
//!   Default bodies follow the renames.
//!   Use `#[sync_name(name)]` for an exact per-method override, including methods that are not themselves `async fn`.
//!   The async trait gets `#[allow(async_fn_in_trait)]`, or you can use `async(flavor = async_trait)`.
//! - **Impls**: Rewrite the self type and trait path via `types(...)`.
//!   Rename methods via `fns(...)`.
//!   `#[sync_name(name)]` overrides `fns(...)` for one method and rewrites calls to that method.
//!   Calls between renamed methods follow automatically.
//!   Methods that no `fns(...)` entry matches keep their names when the sync impl's trait or self type differs from the async impl's, as they cannot clash.
//!   Otherwise (an inherent impl of the same type for both variants) each async method needs a distinct sync name.
//! - **Structs / Enums**: The type is renamed and field types are substituted.
//! - **Imports**: Each imported name that the `types(...)` or `fns(...)` tables rename is imported as written in the async variant and renamed in the sync variant, so `#[ambisync] use store::{AsyncStore, async_read};` replaces a gated import and its sync twin.
//!   Names the tables leave unchanged are imported once for both variants.
//!   An alias must be `_` or a name the tables also rename.
//!
//! When sync and async entry points must coexist on the same trait or impl, use [`macro@paired`] instead.
//! It leaves ordinary members alone and emits a synchronous sibling beside every async method:
//!
//! ```
//! # struct Reader; struct AsyncReader;
//! # impl Reader { fn get(&self) -> u32 { 1 } }
//! # impl AsyncReader { async fn get(&self) -> u32 { 1 } }
//! #[ambisync::paired(
//!     sync(fns("async_{}"), types("Async{}")),
//!     async(feature = "async", flavor = async_trait),
//! )]
//! trait ReadApi: Sync {
//!     fn label(&self) -> &'static str { "reader" }
//!
//!     async fn async_read(&self, reader: &AsyncReader) -> u32 {
//!         reader.get().await
//!     }
//! }
//! ```
//!
//! This produces `read(&Reader)` and the feature-gated `async_read(&AsyncReader)` in `ReadApi`.
//! The `sync(fns(...))` and `sync(types(...))` tables, `async(feature/flavor/send)`, `sync(feature)`, and method-level `#[sync_name]`, `#[sync_signature]`, `#[sync_const]`, `#[sync_attr]`, and `#[async_attr]` options work as they do with [`macro@ambisync`].
//! Item-level renames, declarations, docs, and attributes do not apply because [`macro@paired`] emits one item.
//!
//! Implementors of such a trait annotate their impl the same way, since `#[ambisync]` would emit
//! two impls of the one trait for the same type. Inherent impls are supported too:
//!
//! ```
//! # struct Reader; struct AsyncReader;
//! # impl Reader { fn get(&self) -> u32 { 1 } }
//! # impl AsyncReader { async fn get(&self) -> u32 { 1 } }
//! # #[ambisync::paired(
//! #     sync(fns("async_{}"), types("Async{}")),
//! #     async(feature = "async", flavor = async_trait),
//! # )]
//! # trait ReadApi: Sync {
//! #     fn label(&self) -> &'static str { "reader" }
//! #     async fn async_read(&self, reader: &AsyncReader) -> u32 { reader.get().await }
//! # }
//! struct Passthrough;
//!
//! #[ambisync::paired(
//!     sync(fns("async_{}"), types("Async{}")),
//!     async(feature = "async", flavor = async_trait),
//! )]
//! impl ReadApi for Passthrough {
//!     fn label(&self) -> &'static str { "passthrough" }
//!
//!     async fn async_read(&self, reader: &AsyncReader) -> u32 {
//!         reader.get().await * 2
//!     }
//! }
//! ```
//!
//! Because one item is emitted, `types(...)` applies only within the derived sync methods — it
//! never rewrites the trait name, nor an impl's trait path or self type, which serve both APIs.
//!
//! `#[sync_only]` / `#[async_only]` on an `async fn` emit only that variant instead of a pair,
//! for APIs where just one side has a specialised implementation:
//!
//! ```
//! # struct AsyncHandle;
//! # impl AsyncHandle { async fn load(&self) -> u32 { 1 } }
//! #[ambisync::paired(sync(fns("async_{}")), async(feature = "async"))]
//! trait OneSided {
//!     #[async_only]
//!     async fn async_streaming_read(&self, handle: &AsyncHandle) -> u32;
//! }
//! ```
//!
//! `#[sync_name(name)]` states one method's exact sync name at the method itself, taking precedence over the `fns(...)` table.
//! It also covers methods that are not `async fn`, which the table never renames: a synchronous method may still carry an async name, for example when it returns an async-capable reader rather than a future.
//! Calls and doc mentions follow the override:
//!
//! ```
//! # use ambisync::ambisync;
//! # pub struct Store; pub struct AsyncStore;
//! # pub struct Reader; pub struct AsyncReader;
//! # impl Reader { fn get(&self) -> u32 { 7 } }
//! # impl AsyncReader { async fn get(&self) -> u32 { 7 } }
//! #[ambisync(sync(fns("async_{}"), types("Async{}")))]
//! impl AsyncStore {
//!     // Synchronous, but it belongs to the async API: it returns the async reader, not a future.
//!     #[sync_name(reader)]
//!     fn async_reader(&self) -> AsyncReader {
//!         AsyncReader
//!     }
//!
//!     async fn async_read(&self) -> u32 {
//!         self.async_reader().get().await
//!     }
//! }
//!
//! // Emits the impl as written, plus:
//! //   impl Store {
//! //       fn reader(&self) -> Reader { Reader }
//! //       fn read(&self) -> u32 { self.reader().get() }
//! //   }
//! # assert_eq!(Store.reader().get(), 7);
//! # assert_eq!(Store.read(), 7);
//! ```
//!
//! When a method's sync and async signatures differ beyond naming and asyncness, use
//! `#[sync_signature(fn ...)]`. The declared sync signature is emitted verbatim while the method
//! body is still derived from the async-written source. This is useful for APIs whose async
//! futures require input lifetimes to be tied together even though the sync call does not:
//!
//! ```
//! # use ambisync::ambisync;
//! #[ambisync(sync(types("Async{}")), async(feature = "async"))]
//! trait AsyncBorrow {
//!     #[sync_signature(fn borrow<'a>(&'a self, input: &str) -> &'a str)]
//!     async fn borrow<'a>(&'a self, input: &'a str) -> &'a str;
//! }
//! ```
//!
//! # Divergent code
//!
//! For the minority of code that genuinely differs between variants, use the marker macros:
//!
//! ```
//! #[ambisync::ambisync(sync(name = "label"))]
//! async fn async_label() -> String {
//!     let mode = ambisync::alt!(sync => "sync", async => "async");
//!     let mut out = String::from(mode);
//!     ambisync::sync_only! { out.push_str(" (blocking)"); }
//!     ambisync::async_only! { out.push_str(" (non-blocking)"); }
//!     out
//! }
//! # assert_eq!(label(), "sync (blocking)");
//! ```
//!
//! These are real exported macros, so unexpanded code still parses for rust-analyzer/rustfmt; `#[ambisync]` resolves them during expansion, and each arm is only type-checked in its own expansion, so divergent code can use per-variant dependencies (`rayon` iterators in [`sync_only!`], stream combinators in [`async_only!`], ...).
//!
//! Struct fields, enum variants, trait/impl members, and generic parameters can be kept in only one expansion with `#[sync_only]` / `#[async_only]`:
//!
//! ```
//! #[ambisync::ambisync(sync(name = "Options"))]
//! pub struct AsyncOptions {
//!     pub common: u32,
//!     #[sync_only]
//!     pub threads: usize,      // only on `Options`
//!     #[async_only]
//!     pub concurrency: usize,  // only on `AsyncOptions`
//! }
//!
//! #[ambisync::ambisync(sync(name = "Mode"))]
//! pub enum AsyncMode {
//!     Shared,
//!     #[sync_only]
//!     Blocking { threads: usize },       // only on `Mode`
//!     #[async_only]
//!     Concurrent { concurrency: usize }, // only on `AsyncMode`
//! }
//!
//! #[ambisync::ambisync(sync(name = "Fetch", fns("async_{}")))]
//! pub trait AsyncFetch {
//!     async fn async_get(&self, key: &str) -> Option<Vec<u8>>;
//!     #[sync_only]
//!     fn threads(&self) -> usize;        // only on `Fetch`
//!     #[async_only]
//!     fn concurrency(&self) -> usize;    // only on `AsyncFetch`
//! }
//! # let _ = Options { common: 0, threads: 1 };
//! # let _ = AsyncOptions { common: 0, concurrency: 8 };
//! # let _ = Mode::Blocking { threads: 1 };
//! # let _ = AsyncMode::Concurrent { concurrency: 8 };
//! ```
//!
//! # Tests
//!
//! [`macro@test`] emits a sync `#[test]` plus an async test from one async-written test fn:
//!
//! ```
//! #[ambisync::test(
//!     sync(name = "roundtrip"),
//!     async(feature = "async", test_attr = #[tokio::test]),
//! )]
//! async fn async_roundtrip() {
//!     assert_eq!(async { 1 + 1 }.await, 2); // .await stripped inside macros too
//! }
//! // → #[test] fn roundtrip()  +  #[cfg(feature = "async")] #[tokio::test] async fn async_roundtrip()
//! # fn main() {}
//! ```
//!
//! The full option set of `#[ambisync]` applies, so fixtures can be mapped with `sync(fns(...))` / `sync(types(...))`.
//!
//! # Explicit declarations
//!
//! Either variant of any supported item can supply its complete outer declaration.
//! This is an ordinary Rust item with an empty body.
//! The shell provides the docs, attributes, visibility, name, generics, and bounds exactly as written.
//! The macro attaches the rewritten shared contents: a function's body, a trait/impl's members, a struct's fields, or an enum's variants.
//! Functions also accept the compact body-less `fn name(...);` form.
//!
//! ```
//! # struct Store(u32);
//! # struct AsyncStore(u32);
//! # impl Store { fn get(&self) -> u32 { self.0 } }
//! # impl AsyncStore { async fn get(&self) -> u32 { self.0 } }
//! #[ambisync::ambisync(
//!     sync(declaration {
//!         /// Read using blocking I/O.
//!         #[must_use]
//!         pub fn read(store: &Store) -> u32 {}
//!     }),
//! )]
//! /// Read using asynchronous I/O.
//! pub async fn async_read(store: &AsyncStore) -> u32 {
//!     store.get().await
//! }
//! # assert_eq!(read(&Store(2)), 2);
//! ```
//!
//! The declaration header is emitted verbatim.
//! It is not passed through `types(...)` or renaming.
//! It owns that variant's name, docs, and attributes.
//! It therefore cannot be combined with `name`/`doc`/`attr` for the same variant.
//! With only a sync declaration, the async item keeps its own header.
//! Both declarations may be explicit.
//!
//! # Shared defaults
//!
//! [`macro@scope`] states recurring configuration (patterns, type tables, gates) once for a module:
//!
//! ```
//! # struct Store(u32);
//! # struct AsyncStore(u32);
//! # impl Store { fn get(&self) -> u32 { self.0 } }
//! # impl AsyncStore { async fn get(&self) -> u32 { self.0 } }
//! #[ambisync::scope(sync(fns("async_{}"), types(AsyncStore => Store)))]
//! mod ops {
//!     use super::*;
//!
//!     #[ambisync]
//!     pub async fn async_get(store: &AsyncStore) -> u32 {
//!         store.get().await
//!     }
//! }
//! # fn main() { assert_eq!(ops::get(&Store(7)), 7); }
//! ```
//!
//! Items opt in with a bare `#[ambisync]` / `#[ambisync::test]`.
//! `scope` requires an inline module.
//! For file modules (`mod foo;`), use [`scoped!`](macro@scoped) inside the file with a leading `#![defaults(...)]`.
//! Item-level options override the defaults.
//! Rename tables concatenate, with item entries taking precedence.
//!
//! Crate-wide defaults go in the `Cargo.toml` of the crate using ambisync, in the same syntax as `scope` options:
//!
//! ```toml
//! [package.metadata.ambisync]
//! defaults = '''
//! sync(fns("async_{}"), types("Async{} => Sync{}")),
//! async(feature = "async")
//! '''
//! ```
//!
//! They apply to every ambisync attribute in the crate, beneath scope and item options.
//! An item expanded with crate defaults also depends on `Cargo.toml`, so editing them rebuilds the crate.
//!
//! # Docs
//!
//! Both variants keep the source doc comments.
//! Doc text receives the same token-level substitutions as code.
//! These include the `types(...)` / `fns(...)` tables and item renames, matched at identifier boundaries.
//! Intra-doc links and prose therefore follow each variant's names: \[`AsyncStore`\] becomes \[`Store`\], \[`mod_x::AsyncThing`\] becomes \[`mod_y::Thing`\], and \[`async_read`\] becomes \[`read`\].
//! Fn renames also apply to the last segment of a path, as in calls: \[`AsyncStore::async_read`\] becomes \[`Store::read`\] and \[`Self::async_read`\] becomes \[`Self::read`\].
//! Exact entries apply anywhere in the text, but pattern entries only apply inside code spans and link text, so a prose word such as "Asynchronously" is not renamed by `types("Async{}")`.
//! Append variant-specific paragraphs with `sync(doc = "...")` / `async(doc = "...")`.
//!
//! # Attributes, generics, and qualifiers
//!
//! Use `#[sync_attr(...)]` / `#[async_attr(...)]` for attributes that belong to one variant only.
//! Generic type parameter bounds can likewise diverge without duplicating an item. The source bounds
//! are used unless that variant has an explicit override; an empty override removes all bounds:
//!
//! ```
//! # use ambisync::ambisync;
//! # trait MaybeSend {}
//! #[ambisync(sync(fns("async_{}")))]
//! async fn async_store<#[sync_bounds()] T: MaybeSend>(value: T) {
//!     let _ = value;
//! }
//! # store(String::new());
//! ```
//!
//! A bound that only the async variant needs, such as a `MaybeSend` on data moved into a future, can instead be removed from every generic parameter, where clause, supertrait and associated type of the sync variant with `sync(drop_bounds(...))`.
//! An entry matches a bound whose path ends with the entry's segments (`MaybeSend` matches `my_crate::MaybeSend`); explicit `#[sync_bounds(...)]` overrides are kept as written:
//!
//! ```
//! # use ambisync::ambisync;
//! # trait MaybeSend {}
//! # impl<T> MaybeSend for T {}
//! #[ambisync(sync(fns("async_{}"), drop_bounds(MaybeSend)))]
//! async fn async_store<T: Into<u32> + MaybeSend>(value: T) -> u32 {
//!     value.into()
//! }
//! // Emits, beside `async_store`:
//! //   fn store<T: Into<u32>>(value: T) -> u32 { value.into() }
//! # assert_eq!(store(1u8), 1);
//! ```
//!
//! A generic parameter that only one variant needs, such as the future type of an async callback, can be marked
//! `#[async_only]` (or `#[sync_only]`). The other variant drops it together with the where-clause predicates that bound
//! it; map any remaining mentions with `types(...)`:
//!
//! ```
//! # use std::future::Future;
//! #[ambisync::ambisync(sync(fns("async_{}"), types(Fut => u32)))]
//! async fn async_call<F, #[async_only] Fut>(f: F) -> u32
//! where
//!     F: Fn() -> Fut,
//!     Fut: Future<Output = u32>,
//! {
//!     f().await
//! }
//! // Emits, beside `async_call`:
//! //   fn call<F>(f: F) -> u32 where F: Fn() -> u32 { f() }
//! # assert_eq!(call(|| 1), 1);
//! ```
//!
//! An `async fn` cannot be `const`, so `#[sync_const]` on a function or method makes only its sync variant `const`.
//! Other qualifiers (`unsafe`, `extern "C"`) combine with `async`, so write them in the source and both variants keep them:
//!
//! ```
//! #[ambisync::ambisync(sync(fns("async_{}")))]
//! #[sync_const]
//! async fn async_answer() -> u32 {
//!     42
//! }
//! // Emits, beside `async_answer`:
//! //   const fn answer() -> u32 { 42 }
//! const ANSWER: u32 = answer();
//! # assert_eq!(ANSWER, 42);
//! ```
//!
//! # wasm and `Send`
//!
//! With `async(flavor = async_trait)`, the `send` option sets the `Send`-ness of the emitted async traits/impls.
//! Use this instead of a hand-written `async_trait` attribute: one placed above the ambisync attribute expands first and leaves no `async fn` to derive from, which ambisync reports as an error.
//! Use `send = true` (the default), `send = false` (`?Send`), or `send = cfg(PRED)` (`Send` where the predicate holds and `?Send` elsewhere).
//! The standard native-`Send` / wasm-`?Send` pairing is:
//!
//! ```
//! #[ambisync::ambisync(
//!     sync(name = "Fetch", fns("async_{}")),
//!     async(flavor = async_trait, send = cfg(not(target_arch = "wasm32"))),
//! )]
//! pub trait AsyncFetch {
//!     async fn async_get(&self) -> u32;
//! }
//!
//! // The async trait is emitted with:
//! //   #[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
//! //   #[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
//! ```
//!
//! `flavor = async_trait(path = my_crate::async_trait)` emits another macro in place of `async_trait::async_trait`, such as a re-export or a wrapper that sets its own `Send` policy; `send = false` and `send = cfg(...)` pass it `(?Send)` as they would `async_trait`.
//!
//! The predicate is yours, so thread-capable wasm targets (e.g. `wasm32-wasip1-threads`) and feature-driven policies (`send = cfg(feature = "send")`) need no special support.
//!
//! For hand-written bounds that must relax on single-threaded wasm, define the usual marker traits in your own crate:
//!
//! ```
//! #[cfg(not(target_arch = "wasm32"))]
//! pub trait MaybeSend: Send {}
//! #[cfg(not(target_arch = "wasm32"))]
//! impl<T: Send + ?Sized> MaybeSend for T {}
//!
//! #[cfg(target_arch = "wasm32")]
//! pub trait MaybeSend {}
//! #[cfg(target_arch = "wasm32")]
//! impl<T: ?Sized> MaybeSend for T {}
//! ```
//!
//! `ambisync` deliberately does not export these: in a public bound they would make `ambisync` a semver-relevant dependency of your API, and the cfg policy should stay yours (e.g. `wasm32-wasip1-threads` has real threads and may want a real `Send`).
//!
//! # Limitations
//!
//! - **Syntactic matching only.** Substitutions match paths and types token-for-token
//!   - There is no name resolution or type inference, so aliased spellings must be added to the table.
//! - **Macro bodies are rewritten best-effort** in the sync expansion: `.await` stripping, single-ident type substitutions, and `name(...)` call renames.
//!   - Anything fancier inside `format!`-likes needs [`alt!`].
//!
//! ## Licence
//! `ambisync` is licensed under either of
//!  - the Apache License, Version 2.0 [LICENSE-APACHE](https://docs.rs/crate/ambisync/latest/source/LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0> or
//!  - the MIT license [LICENSE-MIT](https://docs.rs/crate/ambisync/latest/source/LICENSE-MIT) or <http://opensource.org/licenses/MIT>, at your option.
//!
//! Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

pub use ambisync_macros::{ambisync, paired, scope, scoped, test};

/// Expression-level variant selector, resolved by `#[ambisync]` / `#[ambisync::paired]` during expansion.
///
/// `ambisync::alt!(sync => expr_a, async => expr_b)` becomes `expr_a` in the sync expansion and `expr_b` in the async expansion.
/// Each arm is only type-checked in its own expansion.
#[macro_export]
macro_rules! alt {
    ($($tt:tt)*) => {
        ::core::compile_error!(
            "`ambisync::alt!` is only meaningful inside an item annotated with `#[ambisync]` or `#[ambisync::test]`"
        )
    };
}

/// Sync-only marker.
///
/// - As a statement macro (`ambisync::sync_only! { ... }`) inside an `#[ambisync]` or `#[ambisync::paired]` body: the statements are kept only in the sync expansion.
/// - As an attribute (`#[sync_only]`) on a struct field, enum variant, trait/impl member, `#[ambisync::paired]` async method, or generic parameter: the element is kept only in the sync expansion.
///
/// Resolved by `#[ambisync]` / `#[ambisync::paired]` during expansion.
#[macro_export]
macro_rules! sync_only {
    ($($tt:tt)*) => {
        ::core::compile_error!(
            "`ambisync::sync_only!` is only meaningful inside an item annotated with `#[ambisync]` or `#[ambisync::test]`"
        )
    };
}

/// Async-only marker.
///
/// - As a statement macro (`ambisync::async_only! { ... }`) inside an `#[ambisync]` or `#[ambisync::paired]` body: the statements are kept only in the async expansion.
/// - As an attribute (`#[async_only]`) on a struct field, enum variant, trait/impl member, `#[ambisync::paired]` async method, or generic parameter: the element is kept only in the async expansion.
///
/// Resolved by `#[ambisync]` / `#[ambisync::paired]` during expansion.
#[macro_export]
macro_rules! async_only {
    ($($tt:tt)*) => {
        ::core::compile_error!(
            "`ambisync::async_only!` is only meaningful inside an item annotated with `#[ambisync]` or `#[ambisync::test]`"
        )
    };
}
