//! Crate-wide defaults from the `[package.metadata.ambisync]` table of the crate's `Cargo.toml`.
//!
//! ```toml
//! [package.metadata.ambisync]
//! defaults = 'sync(fns("async_{}"), types("Async{} => Sync{}")), async(feature = "async")'
//! ```
//!
//! The `defaults` string holds the same options as `#[ambisync(...)]`.
//! Only the table form above is recognised, with `defaults` as a literal (`'...'`, `'''...'''`) or basic (`"..."`, `"""..."""`) string.

use std::collections::HashMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use proc_macro2::{Span, TokenStream};
use quote::quote;

use crate::config::Config;

const TABLE: &str = "package.metadata.ambisync";

/// The `defaults` string of each manifest read, keyed by its path and modification time, as a proc-macro server may expand items of several crates.
type Cache = HashMap<(PathBuf, Option<SystemTime>), Result<Option<String>, String>>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Crate-wide defaults: the parsed `defaults` of the crate's `Cargo.toml`, and tokens that make the crate depend on its manifest, so that the crate is rebuilt when the defaults change.
pub struct CrateDefaults {
    pub config: Config,
    pub tracking: TokenStream,
}

impl CrateDefaults {
    /// The defaults of the crate being compiled; empty if it has none or its manifest cannot be found.
    pub fn load() -> syn::Result<Self> {
        let Some(manifest) =
            std::env::var_os("CARGO_MANIFEST_DIR").map(|dir| PathBuf::from(dir).join("Cargo.toml"))
        else {
            return Ok(Self::none());
        };
        let modified = std::fs::metadata(&manifest)
            .and_then(|metadata| metadata.modified())
            .ok();
        let defaults = {
            let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
            cache
                .get_or_insert_with(HashMap::new)
                .entry((manifest.clone(), modified))
                .or_insert_with(|| {
                    std::fs::read_to_string(&manifest)
                        .map_or(Ok(None), |text| defaults_in_manifest(&text))
                })
                .clone()
        };
        let defaults = defaults.map_err(|err| manifest_error(&err))?;
        let Some(defaults) = defaults else {
            return Ok(Self::none());
        };
        let tokens = TokenStream::from_str(&defaults)
            .map_err(|err| manifest_error(&format!("cannot tokenize `defaults`: {err}")))?;
        let config = Config::parse_args(tokens)
            .map_err(|err| manifest_error(&format!("invalid `defaults`: {err}")))?;
        Ok(Self {
            config,
            tracking: quote! {
                const _: &[u8] = ::core::include_bytes!(::core::concat!(
                    ::core::env!("CARGO_MANIFEST_DIR"),
                    "/Cargo.toml"
                ));
            },
        })
    }

    fn none() -> Self {
        Self {
            config: Config::default(),
            tracking: TokenStream::new(),
        }
    }
}

fn manifest_error(message: &str) -> syn::Error {
    syn::Error::new(
        Span::call_site(),
        format!("`[{TABLE}]` in Cargo.toml: {message}"),
    )
}

/// The `defaults` string of the `[package.metadata.ambisync]` table of a manifest, if any.
fn defaults_in_manifest(text: &str) -> Result<Option<String>, String> {
    let mut in_table = false;
    let mut rest = text;
    while !rest.is_empty() {
        let (line, next) = rest.split_once('\n').unwrap_or((rest, ""));
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let header = trimmed.split('#').next().unwrap_or_default().trim();
            in_table = header
                .strip_prefix('[')
                .and_then(|header| header.strip_suffix(']'))
                .is_some_and(|name| name.split('.').map(str::trim).eq(TABLE.split('.')));
        } else if in_table {
            if let Some(value) = trimmed
                .strip_prefix("defaults")
                .map(str::trim_start)
                .and_then(|value| value.strip_prefix('='))
            {
                // The value may span lines, so parse it from the remaining text.
                let offset = text.len() - rest.len() + (line.len() - value.len());
                return parse_string(text[offset..].trim_start()).map(Some);
            }
        }
        rest = next;
    }
    Ok(None)
}

/// Parse the TOML string at the start of `text`.
fn parse_string(text: &str) -> Result<String, String> {
    for (delimiter, literal) in [("'''", true), ("\"\"\"", false), ("'", true), ("\"", false)] {
        let Some(body) = text.strip_prefix(delimiter) else {
            continue;
        };
        let multiline = delimiter.len() == 3;
        // A newline directly after the opening delimiter of a multi-line string is trimmed.
        let body = if multiline {
            body.strip_prefix("\r\n")
                .or_else(|| body.strip_prefix('\n'))
                .unwrap_or(body)
        } else {
            body
        };
        return if literal {
            let end = body
                .find(delimiter)
                .ok_or_else(|| "unterminated `defaults` string".to_string())?;
            let value = &body[..end];
            if !multiline && value.contains('\n') {
                return Err("unterminated `defaults` string".to_string());
            }
            Ok(value.to_string())
        } else {
            parse_basic_string(body, delimiter)
        };
    }
    Err("`defaults` must be a string".to_string())
}

/// Parse the body of a basic string up to its closing `delimiter`, resolving escapes.
fn parse_basic_string(body: &str, delimiter: &str) -> Result<String, String> {
    let multiline = delimiter.len() == 3;
    let mut out = String::new();
    let mut rest = body;
    loop {
        if rest.starts_with(delimiter) {
            return Ok(out);
        }
        let mut chars = rest.chars();
        let Some(ch) = chars.next() else {
            break;
        };
        rest = chars.as_str();
        match ch {
            '\\' => {
                let mut chars = rest.chars();
                let Some(escaped) = chars.next() else {
                    break;
                };
                match escaped {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    // A line-ending backslash in a multi-line string trims the whitespace that follows.
                    c if multiline && c.is_whitespace() => {
                        rest = rest.trim_start();
                        continue;
                    }
                    other => return Err(format!("unsupported escape `\\{other}` in `defaults`")),
                }
                rest = chars.as_str();
            }
            '\n' if !multiline => break,
            _ => out.push(ch),
        }
    }
    Err("unterminated `defaults` string".to_string())
}

#[cfg(test)]
mod tests {
    use super::defaults_in_manifest;

    #[test]
    fn reads_the_defaults_string() {
        let manifest = r#"
[package]
name = "x"

[package.metadata.other]
defaults = "ignored"

[package.metadata.ambisync] # comment
defaults = 'sync(fns("async_{}"))'

[dependencies]
"#;
        assert_eq!(
            defaults_in_manifest(manifest),
            Ok(Some(r#"sync(fns("async_{}"))"#.to_string()))
        );
        assert_eq!(defaults_in_manifest("[package]\nname = \"x\"\n"), Ok(None));
    }

    #[test]
    fn reads_every_string_form() {
        let read = |value: &str| {
            defaults_in_manifest(&format!(
                "[package.metadata.ambisync]\ndefaults = {value}\n"
            ))
        };
        assert_eq!(
            read(r#""sync(fns(\"async_{}\"))""#),
            Ok(Some(r#"sync(fns("async_{}"))"#.into()))
        );
        assert_eq!(
            read("'''\nsync(fns(\"async_{}\")),\nasync(feature = \"async\")'''"),
            Ok(Some(
                "sync(fns(\"async_{}\")),\nasync(feature = \"async\")".into()
            ))
        );
        assert_eq!(
            read("\"\"\"\nsync(),\\\n    async()\"\"\""),
            Ok(Some("sync(),async()".into()))
        );
        assert!(read("'unterminated").is_err());
        assert!(read("42").is_err());
    }
}
