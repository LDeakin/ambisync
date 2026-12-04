//! Type/path/call substitution tables applied to the derived sync expansion.
//!
//! The source is written in async form; entries map the async spelling to the sync spelling.
//! Matching is purely syntactic (token-level, after parse normalization).
//! There is no name resolution: aliased spellings must be added to the table by the user.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::{Ident, Path, PathArguments, PathSegment, Token, Type, TypeParamBound};

use crate::config::{Config, RenamePattern};

#[derive(Default)]
pub struct SubstTable {
    /// Whole-type substitutions, keyed by the normalized token string of the async (source) spelling.
    types: Vec<(String, Type)>,
    /// Plain-path substitutions (types whose async spelling is a bare path with no generic arguments).
    /// Used for expression paths (`AsyncStore::new()`), struct literals, patterns, trait bounds and trait-impl targets, where the path may extend past the matched prefix.
    paths: Vec<(Path, Path)>,
    /// Single-ident → single-ident subset of `paths`, safe to apply inside macro token streams.
    idents: Vec<(String, Ident)>,
    /// Call renames: async (source) name → sync name.
    calls: Vec<(String, Ident)>,
    /// Pattern entries from `types("Async{}")`, consulted for bare type idents after the exact tables.
    type_patterns: Vec<RenamePattern>,
    /// Pattern entries from `fns("{}_async")`, consulted for call names after the exact `calls` entries.
    call_patterns: Vec<RenamePattern>,
    /// Trait bounds removed from generic parameters, where clauses and supertraits (`sync(drop_bounds(...))`).
    drop_bounds: Vec<Path>,
    /// Textual spellings of `paths` entries, applied to doc comments at path boundaries (``[`AsyncStore`]`` → ``[`Store`]``).
    doc_texts: Vec<(String, String)>,
    /// Textual spellings of `calls` entries, applied to doc comments at identifier boundaries, including after `::` (``[`Self::async_read`]`` → ``[`Self::read`]``).
    doc_calls: Vec<(String, String)>,
}

impl SubstTable {
    pub fn build(cfg: &Config) -> Self {
        let mut table = Self::default();
        for entry in &cfg.sync.types {
            table.register_type(&entry.async_, &entry.sync, false);
        }
        // The std async closure traits map to the closure traits, after exact entries (which may pin them) but ahead of patterns.
        for (async_, sync) in [
            ("AsyncFn", "Fn"),
            ("AsyncFnMut", "FnMut"),
            ("AsyncFnOnce", "FnOnce"),
        ] {
            for prefix in ["", "std::ops::", "core::ops::"] {
                let parse = |name: &str| {
                    syn::parse_str::<Type>(&format!("{prefix}{name}"))
                        .expect("std closure trait paths are valid types")
                };
                table.register_type(&parse(async_), &parse(sync), false);
            }
        }
        for rename in &cfg.sync.fns {
            table
                .calls
                .push((rename.async_.to_string(), rename.sync.clone()));
            table
                .doc_calls
                .push((rename.async_.to_string(), rename.sync.to_string()));
        }
        table.type_patterns.clone_from(&cfg.sync.type_patterns);
        table.call_patterns.clone_from(&cfg.sync.fn_patterns);
        table.drop_bounds.clone_from(&cfg.sync.drop_bounds);
        table
    }

    fn register_type(&mut self, from: &Type, to: &Type, first: bool) {
        let type_entry = (from.to_token_stream().to_string(), to.clone());
        if first {
            self.types.insert(0, type_entry);
        } else {
            self.types.push(type_entry);
        }

        let (Type::Path(from), Type::Path(to)) = (from, to) else {
            return;
        };
        if from.qself.is_some() || to.qself.is_some() {
            return;
        }

        let path_entry = (from.path.clone(), to.path.clone());
        let doc_entry = (path_doc_text(&from.path), path_doc_text(&to.path));
        if first {
            self.paths.insert(0, path_entry);
            self.doc_texts.insert(0, doc_entry);
        } else {
            self.paths.push(path_entry);
            self.doc_texts.push(doc_entry);
        }

        if from.path.leading_colon.is_none()
            && to.path.leading_colon.is_none()
            && from.path.segments.len() == 1
            && to.path.segments.len() == 1
            && from.path.segments[0].arguments.is_none()
            && to.path.segments[0].arguments.is_none()
        {
            let ident_entry = (
                from.path.segments[0].ident.to_string(),
                to.path.segments[0].ident.clone(),
            );
            if first {
                self.idents.insert(0, ident_entry);
            } else {
                self.idents.push(ident_entry);
            }
        }
    }

    /// Register the annotated type/trait's exact output rename.
    /// These entries take precedence over user substitutions so self-references follow the item name selected for this variant.
    pub fn add_item_type(&mut self, from: &Ident, to: &Ident) {
        if from == to {
            return;
        }
        let from: Type = syn::parse_quote!(#from);
        let to: Type = syn::parse_quote!(#to);
        self.register_type(&from, &to, true);
    }

    /// Register an exact output rename for a free function so recursive calls and references to the source name follow the generated item name.
    pub fn add_item_call(&mut self, from: &Ident, to: &Ident) {
        if from != to {
            self.calls.insert(0, (from.to_string(), to.clone()));
            self.doc_calls.insert(0, (from.to_string(), to.to_string()));
        }
    }

    /// Register an automatic method rename (from renaming the methods of a two-variant trait/impl) so that calls in bodies follow the rename.
    pub fn add_auto_call(&mut self, from: &Ident, to: &Ident) {
        // User-provided `sync(fns(...))` entries were added first and win.
        self.calls.push((from.to_string(), to.clone()));
        if from != to {
            self.doc_calls.push((from.to_string(), to.to_string()));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
            && self.paths.is_empty()
            && self.idents.is_empty()
            && self.calls.is_empty()
            && self.type_patterns.is_empty()
            && self.call_patterns.is_empty()
            && self.drop_bounds.is_empty()
    }

    /// Remove the bounds matching a `drop_bounds` entry, returning whether any were removed.
    /// An entry matches a trait bound whose path ends with the entry's segments, whatever their generic arguments (`MaybeSend` matches `my_crate::MaybeSend`).
    /// `?Sized`-style bounds never match.
    pub fn drop_bounds(&self, bounds: &mut Punctuated<TypeParamBound, Token![+]>) -> bool {
        if self.drop_bounds.is_empty() {
            return false;
        }
        let count = bounds.len();
        *bounds = std::mem::take(bounds)
            .into_iter()
            .filter(|bound| !self.is_dropped_bound(bound))
            .collect();
        bounds.len() != count
    }

    fn is_dropped_bound(&self, bound: &TypeParamBound) -> bool {
        let TypeParamBound::Trait(bound) = bound else {
            return false;
        };
        if bound.maybe.is_some() {
            return false;
        }
        self.drop_bounds.iter().any(|entry| {
            entry.segments.len() <= bound.path.segments.len()
                && entry
                    .segments
                    .iter()
                    .rev()
                    .zip(bound.path.segments.iter().rev())
                    .all(|(entry, actual)| entry.ident == actual.ident)
        })
    }

    pub fn lookup_call(&self, name: &Ident) -> Option<Ident> {
        self.lookup_call_str(&name.to_string())
            .map(|to| Ident::new(&to, name.span()))
    }

    /// Like [`Self::lookup_call`], but only through exact entries, not patterns.
    pub fn lookup_call_exact(&self, name: &Ident) -> Option<Ident> {
        let name_str = name.to_string();
        self.calls
            .iter()
            .find(|(from, _)| *from == name_str)
            .map(|(_, to)| Ident::new(&to.to_string(), name.span()))
    }

    fn lookup_call_str(&self, name: &str) -> Option<String> {
        self.calls
            .iter()
            .find(|(from, _)| from == name)
            .map(|(_, to)| to.to_string())
            .or_else(|| pattern_rename(&self.call_patterns, name))
    }

    /// Whole-type match: returns the replacement if `ty` matches an entry token-for-token.
    pub fn subst_type(&self, ty: &Type) -> Option<Type> {
        if self.types.is_empty() {
            return None;
        }
        let key = ty.to_token_stream().to_string();
        self.types
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, t)| t.clone())
    }

    /// Pattern fallback for type position: rename the leading ident of a plain path type in place (`AsyncGroup<T>` → `Group<T>` under `types("Async{}")`).
    /// Generic arguments are untouched; the caller keeps visiting them.
    pub fn subst_type_pattern(&self, ty: &mut Type) -> bool {
        match ty {
            Type::Path(type_path) if type_path.qself.is_none() => {
                self.pattern_rename_leading_segment(&mut type_path.path)
            }
            _ => false,
        }
    }

    /// Rename a path's leading segment through `type_patterns`, mirroring how exact single-ident entries match a path prefix.
    fn pattern_rename_leading_segment(&self, path: &mut Path) -> bool {
        if path.leading_colon.is_some() {
            return false;
        }
        let Some(first) = path.segments.first_mut() else {
            return false;
        };
        let Some(to) = pattern_rename(&self.type_patterns, &first.ident.to_string()) else {
            return false;
        };
        first.ident = Ident::new(&to, first.ident.span());
        true
    }

    /// Prefix-substitute a path in place (`AsyncStore::new` → `Store::new`).
    /// In expression context, generic arguments on substituted segments get a turbofish (`Foo::<T>`) so the result parses as an expression.
    pub fn subst_path(&self, path: &mut Path, expr_ctx: bool) -> bool {
        for (src, dst) in &self.paths {
            if path.leading_colon.is_some() != src.leading_colon.is_some()
                || path.segments.len() < src.segments.len()
            {
                continue;
            }
            let matches = path
                .segments
                .iter()
                .take(src.segments.len())
                .zip(&src.segments)
                .all(path_segment_matches);
            if !matches {
                continue;
            }

            let mut segments: Punctuated<PathSegment, Token![::]> = Punctuated::new();
            for seg in &dst.segments {
                segments.push(seg.clone());
            }

            // A bare source pattern such as `AsyncTrait => Trait` matches `AsyncTrait<T>` and carries its generic arguments to `Trait<T>`.
            if let (Some(src_last), Some(actual_last), Some(dst_last)) = (
                src.segments.last(),
                path.segments.iter().nth(src.segments.len() - 1),
                segments.last_mut(),
            ) {
                if src_last.arguments.is_none() && dst_last.arguments.is_none() {
                    dst_last.arguments = actual_last.arguments.clone();
                }
            }

            for seg in path.segments.iter().skip(src.segments.len()) {
                segments.push(seg.clone());
            }
            if expr_ctx {
                for seg in &mut segments {
                    if let PathArguments::AngleBracketed(args) = &mut seg.arguments {
                        args.colon2_token = Some(<Token![::]>::default());
                    }
                }
            }
            path.leading_colon = dst.leading_colon;
            path.segments = segments;
            return true;
        }
        // Pattern fallback: the rename is in place, so the segments' own argument
        // spellings (already valid for this position) are preserved as written.
        self.pattern_rename_leading_segment(path)
    }

    /// Best-effort rewriting inside macro token streams for the sync expansion: single-ident type substitutions, and call renames recognized as `name ( ... )` or turbofish `name :: < ... > ( ... )`.
    pub fn rewrite_macro_tokens(&self, tokens: TokenStream) -> TokenStream {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let mut out: Vec<TokenTree> = Vec::with_capacity(trees.len());
        let mut i = 0;
        while i < trees.len() {
            match &trees[i] {
                TokenTree::Group(group) => {
                    let mut new =
                        Group::new(group.delimiter(), self.rewrite_macro_tokens(group.stream()));
                    new.set_span(group.span());
                    out.push(TokenTree::Group(new));
                    i += 1;
                }
                TokenTree::Ident(ident) => {
                    let name = ident.to_string();
                    if let Some(to) = self.lookup_call_str(&name) {
                        if call_follows(&trees, i + 1) {
                            out.push(TokenTree::Ident(Ident::new(&to, ident.span())));
                            i += 1;
                            continue;
                        }
                    }
                    let type_subst = self
                        .idents
                        .iter()
                        .find(|(from, _)| *from == name)
                        .map(|(_, to)| to.to_string())
                        .or_else(|| pattern_rename(&self.type_patterns, &name));
                    if let Some(to) = type_subst {
                        out.push(TokenTree::Ident(Ident::new(&to, ident.span())));
                    } else {
                        out.push(trees[i].clone());
                    }
                    i += 1;
                }
                _ => {
                    out.push(trees[i].clone());
                    i += 1;
                }
            }
        }
        out.into_iter().collect()
    }

    /// Substitute the table's spellings inside doc comment text, matching at identifier boundaries just like the code rewrites: `paths` entries (including module-qualified ones) and `calls` renames.
    /// A match must not be preceded or followed by an identifier character.
    /// A type-namespace match must also not be preceded by `::` (a longer path), while a trailing `::` is fine, mirroring path prefix substitution (`AsyncStore::new`).
    /// A fn-namespace match may follow `::`, mirroring call renames, which rename the last segment of a path (`Self::async_read`, `AsyncStore::async_read`).
    ///
    /// Pattern entries only apply inside code spans and link text (``[`AsyncStore`]``, `[AsyncStore]`), so that prose words such as "Asynchronously" are not mistaken for identifiers matching `types("Async{}")`.
    pub fn rewrite_doc_text(&self, text: &str) -> Option<String> {
        if self.doc_texts.is_empty()
            && self.doc_calls.is_empty()
            && self.type_patterns.is_empty()
            && self.call_patterns.is_empty()
        {
            return None;
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut prev: Option<char> = None;
        let mut changed = false;
        // The backtick run length opening the current code span, and the depth of link text brackets.
        let mut code_span: Option<usize> = None;
        let mut link_depth = 0usize;
        'outer: while !rest.is_empty() {
            if rest.starts_with('`') {
                let run = rest.len() - rest.trim_start_matches('`').len();
                match code_span {
                    None => code_span = Some(run),
                    Some(open) if open == run => code_span = None,
                    Some(_) => {}
                }
                out.push_str(&rest[..run]);
                rest = &rest[run..];
                prev = Some('`');
                continue;
            }
            if code_span.is_none() {
                if rest.starts_with('[') {
                    link_depth += 1;
                } else if rest.starts_with(']') {
                    link_depth = link_depth.saturating_sub(1);
                }
            }
            let ident_boundary = prev.is_none_or(|c| !is_ident_char(c));
            if ident_boundary {
                // Type paths only match from the start of a path, fn names also as its last segment.
                let path_boundary = prev != Some(':');
                let exact = self
                    .doc_texts
                    .iter()
                    .filter(|_| path_boundary)
                    .chain(&self.doc_calls);
                for (from, to) in exact {
                    if rest.starts_with(from.as_str())
                        && rest[from.len()..]
                            .chars()
                            .next()
                            .is_none_or(|c| !is_ident_char(c))
                    {
                        out.push_str(to);
                        rest = &rest[from.len()..];
                        prev = from.chars().next_back();
                        changed = true;
                        continue 'outer;
                    }
                }
                // Pattern fallback: match the whole identifier at this position, in code-like text only.
                let code_like = code_span.is_some() || link_depth > 0;
                let ident_len: usize = rest
                    .chars()
                    .take_while(|c| is_ident_char(*c))
                    .map(char::len_utf8)
                    .sum();
                if code_like && ident_len > 0 {
                    let ident = &rest[..ident_len];
                    let type_rename = if path_boundary {
                        pattern_rename(&self.type_patterns, ident)
                    } else {
                        None
                    };
                    if let Some(to) =
                        type_rename.or_else(|| pattern_rename(&self.call_patterns, ident))
                    {
                        out.push_str(&to);
                        rest = &rest[ident_len..];
                        prev = ident.chars().next_back();
                        changed = true;
                        continue 'outer;
                    }
                }
            }
            let ch = rest.chars().next().expect("rest is non-empty");
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            prev = Some(ch);
        }
        changed.then_some(out)
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the tokens from `i` start a call's argument spelling: `( ... )` directly, or a turbofish `:: < ... > ( ... )`.
/// Only the `:: <` prefix of a turbofish is checked; the generic arguments and the argument group that must follow are left to the caller's token walk.
fn call_follows(trees: &[TokenTree], i: usize) -> bool {
    match trees.get(i) {
        Some(TokenTree::Group(args)) => args.delimiter() == Delimiter::Parenthesis,
        Some(TokenTree::Punct(p1)) if p1.as_char() == ':' => {
            matches!(trees.get(i + 1), Some(TokenTree::Punct(p2)) if p2.as_char() == ':')
                && matches!(trees.get(i + 2), Some(TokenTree::Punct(p3)) if p3.as_char() == '<')
        }
        _ => false,
    }
}

/// First matching pattern wins; a rename only applies when the derived name is itself a valid identifier
/// (so e.g. `async_{}` never rewrites `async_2` into the non-ident `2`).
fn pattern_rename(patterns: &[RenamePattern], name: &str) -> Option<String> {
    patterns.iter().find_map(|pattern| {
        pattern
            .sync_name_str(name)
            .filter(|to| syn::parse_str::<Ident>(to).is_ok())
    })
}

/// A path's doc-comment spelling: its token string with whitespace removed (`mod_x :: AsyncThing` → `mod_x::AsyncThing`).
fn path_doc_text(path: &Path) -> String {
    path.to_token_stream()
        .to_string()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn path_segment_matches((actual, pattern): (&PathSegment, &PathSegment)) -> bool {
    if actual.ident != pattern.ident {
        return false;
    }
    pattern.arguments.is_none()
        || path_arguments_key(&actual.arguments) == path_arguments_key(&pattern.arguments)
}

fn path_arguments_key(arguments: &PathArguments) -> String {
    let mut arguments = arguments.clone();
    if let PathArguments::AngleBracketed(args) = &mut arguments {
        args.colon2_token = None;
    }
    arguments.to_token_stream().to_string()
}

/// Best-effort `.await` stripping inside macro token streams for the sync expansion (e.g. `assert_eq!(x.get().await, 1)`).
pub fn strip_awaits_in_tokens(tokens: TokenStream) -> TokenStream {
    let mut out: Vec<TokenTree> = Vec::new();
    let mut iter = tokens.into_iter().peekable();
    while let Some(tree) = iter.next() {
        match tree {
            TokenTree::Group(group) => {
                let mut new = Group::new(group.delimiter(), strip_awaits_in_tokens(group.stream()));
                new.set_span(group.span());
                out.push(TokenTree::Group(new));
            }
            TokenTree::Punct(punct) if punct.as_char() == '.' => {
                let awaited =
                    matches!(iter.peek(), Some(TokenTree::Ident(next)) if next == "await");
                if awaited {
                    iter.next();
                } else {
                    out.push(TokenTree::Punct(punct));
                }
            }
            other => out.push(other),
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::SubstTable;
    use syn::Type;

    fn table(from: &str, to: &str) -> SubstTable {
        let mut table = SubstTable::default();
        let from: Type = syn::parse_str(from).unwrap();
        let to: Type = syn::parse_str(to).unwrap();
        table.register_type(&from, &to, false);
        table
    }

    #[test]
    fn doc_text_matches_at_identifier_boundaries() {
        let table = table("AsyncStore", "Store");
        assert_eq!(
            table.rewrite_doc_text("[`AsyncStore`], AsyncStore::new, Vec<AsyncStore>"),
            Some("[`Store`], Store::new, Vec<Store>".into())
        );
        // No partial identifiers, no mid-path matches.
        assert_eq!(table.rewrite_doc_text("AsyncStoreExt"), None);
        assert_eq!(table.rewrite_doc_text("MyAsyncStore"), None);
        assert_eq!(table.rewrite_doc_text("other::AsyncStore"), None);
    }

    #[test]
    fn doc_text_patterns_only_rename_code_like_text() {
        let table = SubstTable {
            type_patterns: vec![
                crate::config::RenamePattern::parse(&syn::parse_quote!("Async{}")).unwrap(),
            ],
            ..SubstTable::default()
        };
        assert_eq!(
            table.rewrite_doc_text(
                "Asynchronously reads [`AsyncStore`], [AsyncStore], ``AsyncStore`` and AsyncStore."
            ),
            Some("Asynchronously reads [`Store`], [Store], ``Store`` and AsyncStore.".into())
        );
        assert_eq!(table.rewrite_doc_text("Asynchronously."), None);
    }

    #[test]
    fn doc_fn_renames_match_after_path_separators() {
        let mut table = table("AsyncStore", "Store");
        table.add_auto_call(&syn::parse_quote!(async_read), &syn::parse_quote!(read));
        table.call_patterns =
            vec![crate::config::RenamePattern::parse(&syn::parse_quote!("async_{}")).unwrap()];
        table.type_patterns =
            vec![crate::config::RenamePattern::parse(&syn::parse_quote!("Async{}")).unwrap()];
        assert_eq!(
            table.rewrite_doc_text(
                "[`AsyncStore::async_read`], [`Self::async_write`] and [`other::AsyncThing`]"
            ),
            Some("[`Store::read`], [`Self::write`] and [`other::AsyncThing`]".into())
        );
        // Identifier boundaries still apply after `::`.
        assert_eq!(table.rewrite_doc_text("`Self::my_async_read`"), None);
    }

    #[test]
    fn doc_text_matches_module_qualified_paths() {
        let table = table("mod_x::AsyncThing", "mod_y::Thing");
        assert_eq!(
            table.rewrite_doc_text("see [`mod_x::AsyncThing`] and mod_x::AsyncThing::new"),
            Some("see [`mod_y::Thing`] and mod_y::Thing::new".into())
        );
        assert_eq!(table.rewrite_doc_text("outer::mod_x::AsyncThing"), None);
    }
}
