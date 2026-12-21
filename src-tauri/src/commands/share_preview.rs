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

#[cfg(target_os = "macos")]
pub(super) fn items(
    paths: &[PathBuf],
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
        if let Some(title) = summary(paths) {
            let title = NSString::from_str(&title);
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
            let array = items(&paths).unwrap();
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
                            summary(&paths).unwrap()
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
