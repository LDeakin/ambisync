//! `#[ambisync] use ...;`: import the async names in the async variant and their sync names in the sync variant.

use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::visit_mut::VisitMut;
use syn::{parse_quote, Ident, Item, ItemUse, Path, Token, UseGroup, UsePath, UseRename, UseTree};

use super::{apply_variant_metadata, passthrough_attrs};
use crate::config::Config;
use crate::rewrite::{Rewriter, Variant};
use crate::subst::SubstTable;

/// An import tree split by whether each leaf names something different in the sync variant.
#[derive(Default)]
struct Split {
    /// Leaves the sync tables leave unchanged, imported once for both variants.
    shared: Option<UseTree>,
    /// The leaves that differ, as written.
    async_: Option<UseTree>,
    /// The leaves that differ, renamed for the sync variant.
    sync: Option<UseTree>,
}

pub(super) fn expand_use(item: &ItemUse, cfg: &Config) -> syn::Result<TokenStream> {
    for (variant, name, declaration) in [
        ("sync", &cfg.sync.name, &cfg.sync.declaration),
        ("async", &cfg.async_.name, &cfg.async_.declaration),
    ] {
        if let Some(name) = name {
            return Err(syn::Error::new_spanned(
                name,
                format!("`{variant}(name = ...)` does not apply to a `use` item, which renames each imported name through the tables"),
            ));
        }
        if let Some(declaration) = declaration {
            return Err(syn::Error::new(
                declaration.span(),
                format!("`{variant}(declaration {{ ... }})` does not apply to a `use` item"),
            ));
        }
    }

    let table = SubstTable::build(cfg);
    let Split {
        shared,
        async_,
        sync,
    } = split(&item.tree, &table)?;
    let (Some(async_tree), Some(sync_tree)) = (async_, sync) else {
        return Err(syn::Error::new_spanned(
            &item.tree,
            "no name in this `use` differs between the variants, so there is nothing to pair: remove `#[ambisync]`",
        ));
    };

    let mut out = TokenStream::new();
    if let Some(tree) = shared {
        let mut shared = item.clone();
        shared.tree = tree;
        shared.attrs.retain(|attr| !is_variant_attr(attr.path()));
        if let Some(gate) = shared_gate(cfg) {
            shared.attrs.insert(0, gate);
        }
        shared.to_tokens(&mut out);
    }
    for (variant, tree) in [(Variant::Sync, sync_tree), (Variant::Async, async_tree)] {
        out.extend(emit_variant(item, tree, cfg, variant, &table)?);
    }
    Ok(out)
}

fn emit_variant(
    source: &ItemUse,
    tree: UseTree,
    cfg: &Config,
    variant: Variant,
    table: &SubstTable,
) -> syn::Result<TokenStream> {
    let mut item = source.clone();
    item.tree = tree;
    passthrough_attrs(&mut item.attrs, variant)?;
    let mut item = Item::Use(item);
    if variant.is_sync() {
        // Doc comments follow the sync names, as on other items.
        let mut rewriter = Rewriter::new(variant, table);
        rewriter.visit_item_mut(&mut item);
        if let Some(err) = rewriter.take_error() {
            return Err(err);
        }
    }
    apply_variant_metadata(&mut item, cfg, variant, false)?;
    let gate = if variant.is_sync() {
        &cfg.sync.gate
    } else {
        &cfg.async_.gate
    };
    if let (Some(feature), Item::Use(item_use)) = (gate, &mut item) {
        item_use
            .attrs
            .insert(0, parse_quote!(#[cfg(feature = #feature)]));
    }
    Ok(item.into_token_stream())
}

/// The gate of the shared leaves: present only when both variants are gated.
fn shared_gate(cfg: &Config) -> Option<syn::Attribute> {
    match (&cfg.sync.gate, &cfg.async_.gate) {
        (Some(sync), Some(async_)) if sync.value() == async_.value() => {
            Some(parse_quote!(#[cfg(feature = #sync)]))
        }
        (Some(sync), Some(async_)) => {
            Some(parse_quote!(#[cfg(any(feature = #sync, feature = #async_))]))
        }
        _ => None,
    }
}

fn is_variant_attr(path: &Path) -> bool {
    ["sync_attr", "async_attr"]
        .iter()
        .any(|name| path.is_ident(name) || super::is_ambisync_path(path, name))
}

fn split(tree: &UseTree, table: &SubstTable) -> syn::Result<Split> {
    match tree {
        UseTree::Path(path) => {
            let inner = split(&path.tree, table)?;
            let wrap = |tree: Option<UseTree>| {
                tree.map(|tree| {
                    UseTree::Path(UsePath {
                        ident: path.ident.clone(),
                        colon2_token: path.colon2_token,
                        tree: Box::new(tree),
                    })
                })
            };
            Ok(Split {
                shared: wrap(inner.shared),
                async_: wrap(inner.async_),
                sync: wrap(inner.sync),
            })
        }
        UseTree::Group(group) => {
            let mut shared = Punctuated::<UseTree, Token![,]>::new();
            let mut async_ = shared.clone();
            let mut sync = shared.clone();
            for item in &group.items {
                let part = split(item, table)?;
                shared.extend(part.shared);
                async_.extend(part.async_);
                sync.extend(part.sync);
            }
            let wrap = |items: Punctuated<UseTree, Token![,]>| {
                (!items.is_empty()).then_some(UseTree::Group(UseGroup {
                    brace_token: group.brace_token,
                    items,
                }))
            };
            Ok(Split {
                shared: wrap(shared),
                async_: wrap(async_),
                sync: wrap(sync),
            })
        }
        UseTree::Name(name) if name.ident != "self" => Ok(rename(&name.ident, table)?.map_or_else(
            || shared(tree),
            |ident| paired(tree, UseTree::Name(syn::UseName { ident })),
        )),
        UseTree::Rename(rename_tree) => {
            let ident = rename(&rename_tree.ident, table)?;
            let alias = if rename_tree.rename == "_" {
                None
            } else {
                rename(&rename_tree.rename, table)?
            };
            if ident.is_none() && alias.is_none() {
                return Ok(shared(tree));
            }
            if alias.is_none() && rename_tree.rename != "_" {
                return Err(syn::Error::new_spanned(
                    &rename_tree.rename,
                    format!(
                        "`{}` would name both variants of this import: use an alias that the sync tables rename, or `_`",
                        rename_tree.rename
                    ),
                ));
            }
            Ok(paired(
                tree,
                UseTree::Rename(UseRename {
                    ident: ident.unwrap_or_else(|| rename_tree.ident.clone()),
                    as_token: rename_tree.as_token,
                    rename: alias.unwrap_or_else(|| rename_tree.rename.clone()),
                }),
            ))
        }
        UseTree::Name(_) | UseTree::Glob(_) => Ok(shared(tree)),
    }
}

fn shared(tree: &UseTree) -> Split {
    Split {
        shared: Some(tree.clone()),
        ..Split::default()
    }
}

fn paired(tree: &UseTree, sync: UseTree) -> Split {
    Split {
        shared: None,
        async_: Some(tree.clone()),
        sync: Some(sync),
    }
}

/// The sync name of an imported name: through the type tables, then the fn tables.
fn rename(ident: &Ident, table: &SubstTable) -> syn::Result<Option<Ident>> {
    let mut path = Path::from(ident.clone());
    if table.subst_path(&mut path, false) {
        return match path.get_ident() {
            Some(to) if to == ident => Ok(None),
            Some(to) => Ok(Some(to.clone())),
            None => Err(syn::Error::new_spanned(
                ident,
                format!(
                    "the sync tables map `{ident}` to `{}`, which is not a name a `use` can import",
                    path.to_token_stream()
                ),
            )),
        };
    }
    Ok(table.lookup_call(ident).filter(|to| to != ident))
}
