use std::fs;
use std::path::PathBuf;
use warme_ui::{render_story_png, STORIES};

#[test]
fn storybook_png_snapshots() {
    let update = std::env::var_os("UPDATE_GOLDENS").is_some();
    let snap_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("snapshots");

    for story in STORIES {
        let png_bytes = render_story_png(&story.model)
            .unwrap_or_else(|e| panic!("encode failed for {}: {e}", story.id));
        assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

        let path = snap_dir.join(format!("{}.png", story.id));
        if update {
            fs::create_dir_all(&snap_dir).unwrap();
            fs::write(&path, &png_bytes).unwrap();
        } else {
            let expected = fs::read(&path).unwrap_or_else(|e| {
                panic!(
                    "missing golden {} ({e}); run with UPDATE_GOLDENS=1 to generate",
                    path.display()
                )
            });
            assert_eq!(
                png_bytes, expected,
                "snapshot mismatch for {} ({})",
                story.id, story.label
            );
        }
    }
}