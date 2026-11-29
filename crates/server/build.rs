//! Embed the dashboard build into the binary.
//!
//! `ui/dist` is produced by `make ui` (esbuild). When it is absent, a small
//! fallback page is embedded so `cargo test` and `cargo build` still work on a
//! fresh checkout without Node.

use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let ui = manifest.join("../../ui");
    let dist = ui.join("dist");
    let fallback = ui.join("fallback");

    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed={}", fallback.display());

    let root = if dist.join("index.html").is_file() {
        dist
    } else {
        println!(
            "cargo:warning=dashboard build missing at {}; embedding the fallback page. Run `make ui`.",
            dist.display()
        );
        fallback
    };

    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort_by(|left, right| left.0.cmp(&right.0));
    for (_, absolute) in &files {
        println!("cargo:rerun-if-changed={}", absolute.display());
    }

    let mut generated = String::new();
    generated.push_str("struct Asset {\n");
    generated.push_str("    path: &'static str,\n");
    generated.push_str("    bytes: &'static [u8],\n");
    generated.push_str("    content_type: &'static str,\n");
    generated.push_str("}\n\n");
    generated.push_str("static ASSETS: &[Asset] = &[\n");
    for (relative, absolute) in &files {
        let content_type = content_type(relative);
        generated.push_str(&format!(
            "    Asset {{ path: {relative:?}, bytes: include_bytes!({absolute:?}), content_type: {content_type:?} }},\n",
            absolute = absolute.to_string_lossy(),
        ));
    }
    generated.push_str("];\n");

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    std::fs::write(out.join("ui_assets.rs"), generated).expect("write ui assets");
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        files.push((relative, path));
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
