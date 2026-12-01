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

/// Stops the build with a readable message.
fn fail(message: &str) -> ! {
    eprintln!("build: {message}");
    std::process::exit(1);
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/tabler");
    println!("cargo:rerun-if-changed=../../assets/icons/tabler/icons.json");
    println!("cargo:rerun-if-changed=../../assets/icons/tabler/svg");

    let Ok(manifest_text) = fs::read_to_string(root.join("icons.json")) else {
        fail("assets/icons/tabler/icons.json is missing");
    };
    let Ok(manifest) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&manifest_text)
    else {
        fail("icons.json is not a JSON object");
    };

    let mut names: Vec<&String> = manifest.keys().collect();
    names.sort();

    let mut icons: Vec<(&String, String, String, Vec<u8>)> = Vec::with_capacity(names.len());
    for name in names {
        let Ok(svg) = fs::read(root.join("svg").join(format!("{name}.svg"))) else {
            continue;
        };
        let Some(entry) = manifest.get(name) else {
            continue;
        };
        let category = entry
            .get("category")
            .and_then(serde_json::Value::as_str)
            .map_or_else(String::new, str::to_owned);
        let tags = entry
            .get("tags")
            .and_then(serde_json::Value::as_array)
            .map_or_else(String::new, |tags| {
                tags.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        icons.push((name, category, tags, svg));
    }

    let Some(count) = u32::try_from(icons.len()).ok() else {
        fail("too many icons");
    };
    let mut blob: Vec<u8> = Vec::new();
    blob.extend_from_slice(&count.to_le_bytes());
    for (name, category, tags, svg) in &icons {
        for text in [name.as_str(), category.as_str(), tags.as_str()] {
            let bytes = text.as_bytes();
            let Some(len) = u16::try_from(bytes.len()).ok() else {
                fail("icon metadata exceeds the blob format");
            };
            blob.extend_from_slice(&len.to_le_bytes());
            blob.extend_from_slice(bytes);
        }
        let Some(len) = u32::try_from(svg.len()).ok() else {
            fail("icon SVG exceeds the blob format");
        };
        blob.extend_from_slice(&len.to_le_bytes());
        blob.extend_from_slice(svg);
    }

    let Ok(out_dir) = env::var("OUT_DIR") else {
        fail("OUT_DIR is not set");
    };
    if fs::write(Path::new(&out_dir).join("tabler.bin"), blob).is_err() {
        fail("could not write the icon blob");
    }
}
