//! Prints the image metadata the desktop app reads, one JSON line per path.
//! Used by scripts/compare-image-metadata.mjs to check parity with exifr.

fn main() {
    for path in std::env::args().skip(1) {
        let metadata = renameotron_lib::image_metadata::read(std::path::Path::new(&path));
        println!(
            "{}",
            serde_json::json!({ "path": path, "metadata": metadata })
        );
    }
}
