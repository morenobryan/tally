//! The vendored Tabler icon set: catalogue, search, and GPUI assets.
//!
//! `build.rs` compiles the SVGs and their search metadata into one blob. Parsing
//! happens once; every lookup after that is a slice index. Unknown names render
//! nothing rather than failing, so a vault written by a future build with a
//! newer icon still opens.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use gpui::{AnyElement, AssetSource, Result, Rgba, SharedString, Styled, div, prelude::*, px, svg};

/// How many icons a picker asks for at once.
pub(crate) const PICKER_LIMIT: usize = 240;

/// One icon and its search metadata.
#[derive(Debug)]
pub(crate) struct Icon {
    /// Slug, without the `tabler:` prefix.
    pub(crate) name: &'static str,
    /// Upstream category, used by the picker's chips.
    pub(crate) category: &'static str,
    /// Lowercased tags joined by newlines.
    tags: &'static str,
    /// Raw SVG bytes.
    svg: &'static [u8],
}

/// The parsed set and its name index.
struct Catalogue {
    icons: Vec<Icon>,
    by_name: HashMap<&'static str, usize>,
    categories: Vec<&'static str>,
}

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tabler.bin"));

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(parse)
}

/// Parses the blob. A malformed blob yields an empty catalogue, never a panic.
fn parse() -> Catalogue {
    let mut icons = Vec::new();
    let mut cursor = Cursor::new(BLOB);
    let count = cursor.u32().unwrap_or(0);
    for _ in 0..count {
        let Some(name) = cursor.text() else {
            break;
        };
        let Some(category) = cursor.text() else {
            break;
        };
        let Some(tags) = cursor.text() else {
            break;
        };
        let Some(svg) = cursor.bytes() else {
            break;
        };
        icons.push(Icon {
            name,
            category,
            tags,
            svg,
        });
    }
    let by_name = icons
        .iter()
        .enumerate()
        .map(|(index, icon)| (icon.name, index))
        .collect();
    let mut categories: Vec<&'static str> = icons.iter().map(|icon| icon.category).collect();
    categories.sort_unstable();
    categories.dedup();
    categories.retain(|category| !category.is_empty());
    Catalogue {
        icons,
        by_name,
        categories,
    }
}

/// Returns every icon, in name order.
pub(crate) fn all() -> &'static [Icon] {
    &catalogue().icons
}

/// Returns the non-empty categories, sorted.
pub(crate) fn categories() -> &'static [&'static str] {
    &catalogue().categories
}

/// Returns whether `slug` is a known Tabler name.
pub(crate) fn has(slug: &str) -> bool {
    catalogue().by_name.contains_key(slug)
}

/// Returns the SVG bytes for `slug`.
fn svg_bytes(slug: &str) -> Option<&'static [u8]> {
    let index = *catalogue().by_name.get(slug)?;
    catalogue().icons.get(index).map(|icon| icon.svg)
}

/// Resolves a stored value (`tabler:home`) to a slug.
pub(crate) fn slug(stored: &str) -> Option<&str> {
    stored.strip_prefix("tabler:")
}

/// Searches by name, then tags. Empty queries return the first `limit` icons.
///
/// Name-prefix matches rank above name-contains, which rank above tag matches;
/// ties are broken by name so results are stable between keystrokes.
pub(crate) fn search(query: &str, category: Option<&str>, limit: usize) -> Vec<&'static Icon> {
    let query = query.trim().to_lowercase();
    let mut matches: Vec<(u8, &'static Icon)> = catalogue()
        .icons
        .iter()
        .filter(|icon| category.is_none_or(|wanted| icon.category == wanted))
        .filter_map(|icon| {
            let rank = if query.is_empty() {
                3
            } else if icon.name.starts_with(&query) {
                0
            } else if icon.name.contains(&query) {
                1
            } else if icon.tags.contains(&query) {
                2
            } else {
                return None;
            };
            Some((rank, icon))
        })
        .collect();
    matches.sort_by(|(left_rank, left), (right_rank, right)| {
        left_rank
            .cmp(right_rank)
            .then_with(|| left.name.cmp(right.name))
    });
    matches
        .into_iter()
        .take(limit)
        .map(|(_, icon)| icon)
        .collect()
}

/// Renders an icon as a mask tinted by `color`, or an empty box when unknown.
pub(crate) fn icon(stored: &str, size: f32, color: Rgba) -> AnyElement {
    slug(stored).filter(|slug| has(slug)).map_or_else(
        || div().size(px(size)).flex_shrink_0().into_any_element(),
        |slug| {
            svg()
                .path(format!("icons/tabler/{slug}.svg"))
                .size(px(size))
                .flex_shrink_0()
                .text_color(color)
                .into_any_element()
        },
    )
}

/// Serves the compiled blob to GPUI's SVG renderer.
pub(crate) struct TallyAssets;

impl AssetSource for TallyAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let slug = path
            .strip_prefix("icons/tabler/")
            .and_then(|rest| rest.strip_suffix(".svg"));
        Ok(slug.and_then(svg_bytes).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path.trim_end_matches('/') != "icons/tabler" {
            return Ok(Vec::new());
        }
        Ok(catalogue()
            .icons
            .iter()
            .map(|icon| SharedString::from(icon.name))
            .collect())
    }
}

/// A little-endian reader over the compiled blob.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn u16(&mut self) -> Option<u16> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(2)?)?;
        self.at = self.at.checked_add(2)?;
        Some(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]))
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(4)?)?;
        self.at = self.at.checked_add(4)?;
        Some(u32::from_le_bytes([
            *bytes.first()?,
            *bytes.get(1)?,
            *bytes.get(2)?,
            *bytes.get(3)?,
        ]))
    }

    fn text(&mut self) -> Option<&'a str> {
        let len = usize::from(self.u16()?);
        let bytes = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at = self.at.checked_add(len)?;
        std::str::from_utf8(bytes).ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u32()?).ok()?;
        let bytes = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at = self.at.checked_add(len)?;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_is_complete_and_every_icon_has_svg() {
        assert!(all().len() >= 5_000, "vendored set is present");
        for icon in all() {
            assert_ne!(icon.name, "");
            assert!(icon.svg.starts_with(b"<svg"), "{} has SVG bytes", icon.name);
            assert!(icon.svg.ends_with(b"</svg>"), "{} is complete", icon.name);
        }
        assert!(has("home"));
        assert!(!has("not-a-real-icon"));
    }

    #[test]
    fn search_ranks_names_before_tags_and_finds_tag_words() {
        let results = search("home", None, 20);
        assert_eq!(results.first().map(|icon| icon.name), Some("home"));
        assert!(
            search("house", None, 20)
                .iter()
                .any(|icon| icon.name == "home")
        );
        assert!(
            search("", Some("Buildings"), 5)
                .iter()
                .all(|icon| icon.category == "Buildings")
        );
        assert_eq!(search("zzzzzz", None, 20).len(), 0);
        assert_ne!(categories().len(), 0);
    }

    #[test]
    fn asset_source_serves_known_paths_only() {
        let assets = TallyAssets;
        let loaded = assets.load("icons/tabler/home.svg").unwrap();
        assert!(loaded.is_some_and(|bytes| bytes.starts_with(b"<svg")));
        assert!(assets.load("icons/tabler/nope.svg").unwrap().is_none());
        assert!(assets.load("elsewhere.png").unwrap().is_none());
        assert_eq!(assets.list("icons/tabler").unwrap().len(), all().len());
    }
}
