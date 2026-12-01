//! Compiles the vendored Tabler set into one blob for the asset source.
//!
//! The manifest carries the search metadata; the SVG files carry the paths.
//! Writing one blob keeps startup reading a single allocation instead of
//! opening thousands of files, and makes the icon set part of the binary with
//! no runtime path to resolve.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/tabler");
    println!("cargo:rerun-if-changed=../../assets/icons/tabler/icons.json");
    println!("cargo:rerun-if-changed=../../assets/icons/tabler/svg");

    let manifest_text = fs::read_to_string(root.join("icons.json"))
        .expect("assets/icons/tabler/icons.json is vendored");
    let manifest: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(&manifest_text).expect("icons.json is valid JSON");

    let mut names: Vec<&String> = manifest.keys().collect();
    names.sort();

    let mut icons: Vec<(String, String, String, Vec<u8>)> = Vec::with_capacity(names.len());
    for name in names {
        let path = root.join("svg").join(format!("{name}.svg"));
        let Ok(svg) = fs::read(&path) else {
            continue;
        };
        let entry = &manifest[name];
        let category = entry
            .get("category")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let tags = entry
            .get("tags")
            .and_then(|value| value.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag.as_str())
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        icons.push((name.clone(), category.to_owned(), tags, svg));
    }

    let mut blob: Vec<u8> = Vec::new();
    let count = u32::try_from(icons.len()).expect("icon count fits u32");
    blob.extend_from_slice(&count.to_le_bytes());
    for (name, category, tags, svg) in &icons {
        for text in [name, category, tags] {
            let bytes = text.as_bytes();
            let len = u16::try_from(bytes.len()).expect("icon metadata fits u16");
            blob.extend_from_slice(&len.to_le_bytes());
            blob.extend_from_slice(bytes);
        }
        let len = u32::try_from(svg.len()).expect("icon svg fits u32");
        blob.extend_from_slice(&len.to_le_bytes());
        blob.extend_from_slice(svg);
    }

    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR is set")).join("tabler.bin");
    fs::write(out, blob).expect("write the icon blob");
}
