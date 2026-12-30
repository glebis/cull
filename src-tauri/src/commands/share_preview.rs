//! AppKit on macOS 15 labels an MP4 as Video on its own but counts it
//! as a Document in an aggregate preview. Keep the actual file URLs.
use std::path::PathBuf;

fn summary(paths: &[PathBuf]) -> Option<String> {
    if paths.len() < 2 {
        return None;
    }
    let mut videos = 0;
    for path in paths {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mp4" => videos += 1,
            "jpg" | "jpeg" | "png" => {}
            _ => return None,
        }
    }
    let images = paths.len() - videos;
    match (images, videos) {
        (_, 0) => None,
        (0, n) => Some(format!("{n} Videos")),
        (i, v) => Some(format!(
            "{i} Image{} and {v} Video{}",
            if i == 1 { "" } else { "s" },
            if v == 1 { "" } else { "s" }
        )),
    }
}

// Count the exact files being shared, including repeated entries. Never
// substitute a partial total when a file disappears or metadata is unavailable.
fn total_bytes(paths: &[PathBuf]) -> Option<i64> {
    paths.iter().try_fold(0i64, |total, path| {
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        total.checked_add(i64::try_from(metadata.len()).ok()?)
    })
}

#[cfg(target_os = "macos")]
pub(super) fn title(paths: &[PathBuf]) -> Option<String> {
    use objc2_foundation::{NSByteCountFormatter, NSByteCountFormatterCountStyle};
    if !objc2::available!(macos = 13.0) {
        return None;
    }
    let label = summary(paths)?;
    let Some(bytes) = total_bytes(paths) else {
        return Some(label);
    };
    let size = NSByteCountFormatter::stringFromByteCount_countStyle(
        bytes,
        NSByteCountFormatterCountStyle::File,
    );
    // AppKit hides its size subtitle for a custom preview. A separate line
    // also keeps the localized unit next to its number in the narrow popover.
    Some(format!("{label}\n{size}"))
}

#[cfg(target_os = "macos")]
pub(super) fn items(
    paths: &[PathBuf],
    title: Option<&str>,
) -> Result<objc2::rc::Retained<objc2_foundation::NSArray>, String> {
    use objc2::{runtime::AnyObject, AllocAnyThread};
    use objc2_app_kit::{NSImage, NSPreviewRepresentingActivityItem};
    use objc2_foundation::{NSArray, NSString, NSURL};

    let urls = paths
        .iter()
        .map(|path| {
            NSURL::from_file_path(path)
                .ok_or_else(|| format!("Could not create file URL for {}", path.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut refs: Vec<&AnyObject> = urls.iter().map(|u| -> &AnyObject { u }).collect();
    // A single preview supplies the title for the entire picker. Wrapping
    // every URL makes AppKit display "Plain Text" for a mixed selection.
    let preview;
    if objc2::available!(macos = 13.0) {
        if let Some(title) = title {
            let title = NSString::from_str(title);
            let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str("photo.on.rectangle"),
                Some(&title),
            );
            // SAFETY: the item is the original NSURL. AppKit retains it and
            // NSArray retains the wrapper and all remaining URLs in order.
            preview = unsafe {
                NSPreviewRepresentingActivityItem::initWithItem_title_image_icon(
                    NSPreviewRepresentingActivityItem::alloc(),
                    refs[0],
                    Some(&title),
                    None,
                    icon.as_deref(),
                )
            };
            refs[0] = &preview;
        }
    }
    Ok(NSArray::from_slice(&refs))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn share_preview_sums_all_copies_or_omits_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("001.jpg");
        let video = dir.path().join("002.mp4");
        std::fs::write(&image, [0; 601]).unwrap();
        std::fs::write(&video, [0; 402]).unwrap();
        assert_eq!(total_bytes(&[image.clone(), video.clone()]), Some(1003));
        assert_eq!(total_bytes(&[video.clone(), video.clone()]), Some(804));
        assert_eq!(
            total_bytes(&[image.clone(), dir.path().join("missing.mp4")]),
            None
        );
        assert_eq!(total_bytes(&[video, dir.path().to_owned()]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn share_preview_places_the_formatted_total_below_the_video_label() {
        use objc2_foundation::{NSByteCountFormatter, NSByteCountFormatterCountStyle};
        let dir = tempfile::tempdir().unwrap();
        let paths = [dir.path().join("001.jpg"), dir.path().join("002.mp4")];
        if !objc2::available!(macos = 13.0) {
            assert_eq!(title(&paths), None);
            return;
        }
        assert_eq!(title(&paths).as_deref(), Some("1 Image and 1 Video"));
        std::fs::write(&paths[0], vec![0; 60720]).unwrap();
        std::fs::write(&paths[1], vec![0; 15607]).unwrap();
        let size = NSByteCountFormatter::stringFromByteCount_countStyle(
            76327,
            NSByteCountFormatterCountStyle::File,
        );
        assert_eq!(title(&paths), Some(format!("1 Image and 1 Video\n{size}")));
        assert_eq!(title(&paths[1..]), None);
        assert_eq!(title(&[paths[0].clone(), paths[0].clone()]), None);
    }

    #[test]
    fn share_preview_counts_media_without_relabeling_unknown_files() {
        let title = |names: &[&str]| summary(&names.iter().map(PathBuf::from).collect::<Vec<_>>());
        for files in [
            &[][..],
            &["a.mp4"],
            &["a.jpg", "b.jpg"],
            &["a.mp4", "b.pdf"],
            &["a.mp4", "b"],
        ] {
            assert_eq!(title(files), None);
        }
        for files in [["a.jpg", "b.mp4"], ["b.MP4", "a.JPEG"]] {
            assert_eq!(title(&files).as_deref(), Some("1 Image and 1 Video"));
        }
        assert_eq!(title(&["a.mp4", "b.mp4"]).as_deref(), Some("2 Videos"));
        assert_eq!(
            title(&["a.png", "b.jpg", "c.mp4", "d.mp4"]).as_deref(),
            Some("2 Images and 2 Videos")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn share_preview_preserves_file_urls_and_order() {
        use objc2_app_kit::{
            NSPreviewRepresentableActivityItem, NSPreviewRepresentingActivityItem,
        };
        use objc2_foundation::NSURL;
        for names in [
            &["001.jpg", "002.mp4"][..],
            &["001.mp4", "002.jpg", "003.mp4"],
            &["001.mp4", "002.mp4"],
            &["001.mp4"],
            &["001.jpg", "002.jpg"],
        ] {
            let paths: Vec<_> = names
                .iter()
                .map(|n| PathBuf::from("/tmp/Cull test").join(n))
                .collect();
            let label = title(&paths);
            let array = items(&paths, label.as_deref()).unwrap();
            assert_eq!(array.len(), paths.len());
            for (index, path) in paths.iter().enumerate() {
                let item = array.objectAtIndex(index);
                let actual =
                    if index == 0 && objc2::available!(macos = 13.0) && summary(&paths).is_some() {
                        let preview = item
                            .downcast_ref::<NSPreviewRepresentingActivityItem>()
                            .unwrap();
                        assert_eq!(
                            preview.title().unwrap().to_string(),
                            label.as_deref().unwrap()
                        );
                        preview.item()
                    } else {
                        item
                    };
                assert_eq!(
                    actual.downcast_ref::<NSURL>().unwrap(),
                    &*NSURL::from_file_path(path).unwrap()
                );
            }
        }
    }
}
