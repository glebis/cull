use crate::db_core::db::Database;
use crate::db_core::models::{ReferencedSource, ReferencedSourceKind};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub type MountedSourceKind = ReferencedSourceKind;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MountedSource {
    pub platform_volume_id: Option<String>,
    pub display_name: String,
    pub mount_path: PathBuf,
    pub kind: MountedSourceKind,
    pub capacity_bytes: Option<u64>,
    pub writable: bool,
}

pub trait MountedSourceProvider: Send + Sync {
    fn list_mounted_sources(&self) -> Result<Vec<MountedSource>, String>;
}

fn include_platform_volume(
    is_root: bool,
    is_internal: bool,
    is_browsable: bool,
    is_removable: bool,
    is_ejectable: bool,
) -> bool {
    !is_root && is_browsable && (!is_internal || is_removable || is_ejectable)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MountedSourceRefresh {
    pub online: Vec<ReferencedSource>,
    pub offline_ids: Vec<String>,
}

// A path or label can be reused by an unrelated card. Never pick a winner
// among clones, even when one happens to occupy the remembered path.
fn unique_mount(mount: &MountedSource, all: &[MountedSource]) -> bool {
    let Some(id) = mount.platform_volume_id.as_deref() else {
        return false;
    };
    !id.trim().is_empty()
        && id.trim() == id
        && mount.mount_path.is_absolute()
        && mount.mount_path.to_str().is_some()
        && all
            .iter()
            .filter(|other| {
                other
                    .platform_volume_id
                    .as_deref()
                    .is_some_and(|other_id| other_id.trim().eq_ignore_ascii_case(id))
            })
            .count()
            == 1
        && all
            .iter()
            .filter(|other| other.mount_path == mount.mount_path)
            .count()
            == 1
}

pub fn refresh_mounted_sources(
    db: &Database,
    provider: &dyn MountedSourceProvider,
) -> Result<MountedSourceRefresh, String> {
    let discovered = provider.list_mounted_sources()?;
    let mut remembered = db
        .list_referenced_sources()
        .map_err(|err| err.to_string())?;
    let now = Utc::now().to_rfc3339();
    let mut online = Vec::with_capacity(discovered.len());
    let mut mounts = Vec::new();
    for mounted in discovered
        .iter()
        .filter(|mount| unique_mount(mount, &discovered))
    {
        let volume_id = mounted.platform_volume_id.as_deref().unwrap();
        let mut matches = remembered.iter().enumerate().filter(|(_, source)| {
            source
                .platform_volume_id
                .as_deref()
                .is_some_and(|id| id.trim().eq_ignore_ascii_case(volume_id))
        });
        let existing = matches.next().map(|(index, _)| index);
        if matches.next().is_some()
            || existing.is_some_and(|index| {
                let source = &remembered[index];
                source.source_kind == ReferencedSourceKind::Folder
                    || source
                        .capacity_bytes
                        .zip(mounted.capacity_bytes)
                        .is_some_and(|(old, new)| old != new)
            })
        {
            continue;
        }
        mounts.push((mounted, existing));
    }

    // Retire stale paths before a replacement is published, even if a later
    // reconnect fails or spends a long time verifying removable media.
    let mut offline_ids = Vec::new();
    for (index, source) in remembered.iter_mut().enumerate() {
        let mut next = source.clone();
        let available = if source.source_kind == ReferencedSourceKind::Folder {
            let present = source
                .last_mount_path
                .as_deref()
                .is_some_and(|path| std::path::Path::new(path).is_dir());
            if present && source.offline_at.is_some() {
                next.offline_at = None;
                next.last_seen_at = now.clone();
            }
            present
        } else {
            let matched = mounts.iter().find(|(_, id)| *id == Some(index));
            if matched.is_some_and(|(mount, _)| {
                mount.mount_path.to_str() != source.last_mount_path.as_deref()
            }) {
                next.offline_at.get_or_insert_with(|| now.clone());
            }
            matched.is_some()
        };
        if !available {
            next.offline_at.get_or_insert_with(|| now.clone());
            offline_ids.push(source.id.clone());
        }
        if next != *source {
            db.update_observed_source(source, &next)
                .map_err(|err| err.to_string())?;
            *source = next;
        }
    }

    for (mounted, index) in mounts {
        let existing = index.map(|index| &remembered[index]);
        let mut source = existing.cloned().unwrap_or_else(|| ReferencedSource {
            id: Uuid::new_v4().to_string(),
            platform_volume_id: mounted.platform_volume_id.clone(),
            display_name: mounted.display_name.clone(),
            last_mount_path: Some(mounted.mount_path.to_string_lossy().to_string()),
            source_kind: mounted.kind.clone(),
            capacity_bytes: mounted.capacity_bytes,
            recursive_default: false,
            settings_json: serde_json::json!({ "writable": mounted.writable }).to_string(),
            last_seen_at: now.clone(),
            offline_at: None,
        });

        let mount_path = mounted.mount_path.to_string_lossy().to_string();
        let settings_json = serde_json::json!({ "writable": mounted.writable }).to_string();
        let is_new = existing.is_none();
        let needs_reconnect = existing.is_some()
            && (source.last_mount_path.as_deref() != Some(mount_path.as_str())
                || source.offline_at.is_some());
        let metadata_changed = source.display_name != mounted.display_name
            || source.source_kind != mounted.kind
            || mounted.capacity_bytes.is_some() && source.capacity_bytes != mounted.capacity_bytes
            || source.settings_json != settings_json;
        if is_new || needs_reconnect || metadata_changed {
            source.display_name = mounted.display_name.clone();
            source.last_mount_path = Some(mount_path);
            source.source_kind = mounted.kind.clone();
            source.capacity_bytes = mounted.capacity_bytes.or(source.capacity_bytes);
            source.settings_json = settings_json;
            source.last_seen_at = now.clone();
            source.offline_at = None;
            if needs_reconnect {
                db.reconnect_referenced_source(existing.unwrap(), &source, || {
                    provider.list_mounted_sources().is_ok_and(|current| {
                        current.contains(mounted) && unique_mount(mounted, &current)
                    })
                })
                .map_err(|err| err.to_string())?;
            } else if let Some(previous) = existing {
                db.update_observed_source(previous, &source)
                    .map_err(|err| err.to_string())?;
            } else {
                db.upsert_referenced_source(&source)
                    .map_err(|err| err.to_string())?;
            }
        }
        online.push(source);
    }

    online.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    offline_ids.sort();
    Ok(MountedSourceRefresh {
        online,
        offline_ids,
    })
}

pub struct MountedSourceMonitor {
    cancelled: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MountedSourceMonitor {
    pub fn start(
        db: Database,
        provider: Arc<dyn MountedSourceProvider>,
        interval: Duration,
        on_changed: impl Fn(MountedSourceRefresh) + Send + 'static,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        let thread = std::thread::Builder::new()
            .name("cull-mounted-sources".to_string())
            .spawn(move || {
                let mut last_fingerprint: Option<(Vec<(String, Option<String>)>, Vec<String>)> =
                    None;
                while !worker_cancelled.load(Ordering::Relaxed) {
                    if let Ok(refresh) = refresh_mounted_sources(&db, provider.as_ref()) {
                        let fingerprint = (
                            refresh
                                .online
                                .iter()
                                .map(|source| (source.id.clone(), source.last_mount_path.clone()))
                                .collect(),
                            refresh.offline_ids.clone(),
                        );
                        if last_fingerprint.as_ref() != Some(&fingerprint) {
                            on_changed(refresh.clone());
                            last_fingerprint = Some(fingerprint);
                        }
                    }
                    let slices = (interval.as_millis() / 100).max(1) as usize;
                    for _ in 0..slices {
                        if worker_cancelled.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .ok();
        Self { cancelled, thread }
    }
}

impl Drop for MountedSourceMonitor {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "macos")]
pub struct PlatformMountedSourceProvider;

#[cfg(target_os = "macos")]
impl MountedSourceProvider for PlatformMountedSourceProvider {
    fn list_mounted_sources(&self) -> Result<Vec<MountedSource>, String> {
        #[cfg(cull_native_smoke)]
        if crate::recovery_smoke::active() {
            return Ok(vec![]);
        }
        use objc2::runtime::AnyObject;
        use objc2_foundation::{
            NSFileManager, NSNumber, NSString, NSURLVolumeIsBrowsableKey,
            NSURLVolumeIsEjectableKey, NSURLVolumeIsInternalKey, NSURLVolumeIsReadOnlyKey,
            NSURLVolumeIsRemovableKey, NSURLVolumeLocalizedNameKey, NSURLVolumeTotalCapacityKey,
            NSURLVolumeUUIDStringKey, NSVolumeEnumerationOptions, NSURL,
        };

        fn value(
            url: &NSURL,
            key: &objc2_foundation::NSURLResourceKey,
        ) -> Option<objc2::rc::Retained<AnyObject>> {
            let mut value = None;
            unsafe { url.getResourceValue_forKey_error(&mut value, key).ok()? };
            value
        }
        fn string_value(url: &NSURL, key: &objc2_foundation::NSURLResourceKey) -> Option<String> {
            value(url, key)?
                .downcast_ref::<NSString>()
                .map(ToString::to_string)
        }
        fn bool_value(url: &NSURL, key: &objc2_foundation::NSURLResourceKey) -> Option<bool> {
            value(url, key)?
                .downcast_ref::<NSNumber>()
                .map(NSNumber::as_bool)
        }
        fn u64_value(url: &NSURL, key: &objc2_foundation::NSURLResourceKey) -> Option<u64> {
            value(url, key)?
                .downcast_ref::<NSNumber>()
                .map(NSNumber::as_u64)
        }

        let manager = NSFileManager::defaultManager();
        let volumes = manager
            .mountedVolumeURLsIncludingResourceValuesForKeys_options(
                None,
                NSVolumeEnumerationOptions::SkipHiddenVolumes,
            )
            .ok_or_else(|| "macOS did not return mounted volumes".to_string())?;
        let mut result = Vec::new();
        for url in volumes.iter() {
            let Some(path) = url.path().map(|path| PathBuf::from(path.to_string())) else {
                continue;
            };
            let removable = bool_value(&url, unsafe { NSURLVolumeIsRemovableKey }).unwrap_or(false);
            let ejectable = bool_value(&url, unsafe { NSURLVolumeIsEjectableKey }).unwrap_or(false);
            if !include_platform_volume(
                path == PathBuf::from("/"),
                bool_value(&url, unsafe { NSURLVolumeIsInternalKey }).unwrap_or(false),
                bool_value(&url, unsafe { NSURLVolumeIsBrowsableKey }).unwrap_or(true),
                removable,
                ejectable,
            ) {
                continue;
            }
            let kind = if removable {
                ReferencedSourceKind::SdCard
            } else if ejectable {
                ReferencedSourceKind::ExternalDrive
            } else {
                ReferencedSourceKind::MountedVolume
            };
            let display_name = string_value(&url, unsafe { NSURLVolumeLocalizedNameKey })
                .or_else(|| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_string())
                })
                .unwrap_or_else(|| "External volume".to_string());
            result.push(MountedSource {
                platform_volume_id: string_value(&url, unsafe { NSURLVolumeUUIDStringKey }),
                display_name,
                mount_path: path,
                kind,
                capacity_bytes: u64_value(&url, unsafe { NSURLVolumeTotalCapacityKey }),
                writable: !bool_value(&url, unsafe { NSURLVolumeIsReadOnlyKey }).unwrap_or(false),
            });
        }
        Ok(result)
    }
}

#[cfg(not(target_os = "macos"))]
pub struct PlatformMountedSourceProvider;

#[cfg(not(target_os = "macos"))]
impl MountedSourceProvider for PlatformMountedSourceProvider {
    fn list_mounted_sources(&self) -> Result<Vec<MountedSource>, String> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use tempfile::tempdir;

    #[derive(Default)]
    struct FakeProvider {
        sources: Mutex<Vec<MountedSource>>,
    }

    impl FakeProvider {
        fn set(&self, sources: Vec<MountedSource>) {
            *self.sources.lock() = sources;
        }
    }

    impl MountedSourceProvider for FakeProvider {
        fn list_mounted_sources(&self) -> Result<Vec<MountedSource>, String> {
            Ok(self.sources.lock().clone())
        }
    }

    fn mounted(volume_id: &str, path: &str) -> MountedSource {
        MountedSource {
            platform_volume_id: Some(volume_id.to_string()),
            display_name: "UNTITLED".to_string(),
            mount_path: PathBuf::from(path),
            kind: ReferencedSourceKind::SdCard,
            capacity_bytes: Some(64_000_000_000),
            writable: true,
        }
    }

    #[test]
    fn removable_volume_is_included_even_when_macos_reports_it_internal() {
        assert!(include_platform_volume(false, true, true, true, true));
    }

    #[test]
    fn non_removable_internal_volume_stays_excluded() {
        assert!(!include_platform_volume(false, true, true, false, false));
    }

    #[test]
    fn mounted_source_becomes_offline_when_removed() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        fake.set(vec![mounted("volume-1", "/Volumes/CARD")]);
        let first = refresh_mounted_sources(&db, &fake).unwrap();
        assert_eq!(first.online.len(), 1);
        let source_id = first.online[0].id.clone();

        fake.set(Vec::new());
        let refresh = refresh_mounted_sources(&db, &fake).unwrap();
        assert_eq!(refresh.offline_ids, vec![source_id]);
    }

    #[test]
    fn refresh_reports_a_source_that_was_already_offline() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        db.upsert_referenced_source(&ReferencedSource {
            id: "already-offline".to_string(),
            platform_volume_id: Some("volume-offline".to_string()),
            display_name: "UNTITLED".to_string(),
            last_mount_path: Some("/Volumes/UNTITLED".to_string()),
            source_kind: ReferencedSourceKind::SdCard,
            capacity_bytes: Some(64_000_000_000),
            recursive_default: false,
            settings_json: "{}".to_string(),
            last_seen_at: "2026-08-31T10:00:00Z".to_string(),
            offline_at: Some("2026-08-31T11:00:00Z".to_string()),
        })
        .unwrap();

        let refresh = refresh_mounted_sources(&db, &fake).unwrap();

        assert_eq!(refresh.offline_ids, vec!["already-offline"]);
    }

    #[test]
    fn same_volume_at_a_new_path_reconnects_existing_source() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        fake.set(vec![mounted("volume-1", "/Volumes/CARD")]);
        let first = refresh_mounted_sources(&db, &fake).unwrap();
        fake.set(vec![mounted("volume-1", "/Volumes/CARD 1")]);
        let second = refresh_mounted_sources(&db, &fake).unwrap();
        assert_eq!(second.online[0].id, first.online[0].id);
        assert_eq!(
            second.online[0].last_mount_path.as_deref(),
            Some("/Volumes/CARD 1")
        );
    }

    #[test]
    fn different_volume_at_the_same_path_creates_a_distinct_source() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        fake.set(vec![mounted("volume-1", "/Volumes/CARD")]);
        let first = refresh_mounted_sources(&db, &fake).unwrap();
        fake.set(vec![mounted("volume-2", "/Volumes/CARD")]);
        let second = refresh_mounted_sources(&db, &fake).unwrap();
        assert_ne!(second.online[0].id, first.online[0].id);
        assert_eq!(second.offline_ids, vec![first.online[0].id.clone()]);
    }
    #[test]
    fn ambiguous_or_unknown_mounts_never_reuse_the_remembered_card() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        let card = mounted("vol", "/Volumes/CARD");
        fake.set(vec![card.clone()]);
        let first = refresh_mounted_sources(&db, &fake)
            .unwrap()
            .online
            .remove(0);
        let mut anonymous = card.clone();
        anonymous.platform_volume_id = None;
        let mut replacement = card.clone();
        replacement.capacity_bytes = Some(42);
        for mounts in [
            vec![card.clone(), mounted("VOL", "/Volumes/CARD 1")],
            vec![card.clone(), mounted("other", "/Volumes/CARD")],
            vec![anonymous],
            vec![mounted(" ", "/Volumes/CARD")],
            vec![replacement],
        ] {
            fake.set(mounts);
            let result = refresh_mounted_sources(&db, &fake).unwrap();
            assert!(result.online.is_empty());
            assert_eq!(result.offline_ids, vec![first.id.clone()]);
            assert_eq!(db.list_referenced_sources().unwrap().len(), 1);
        }
        fake.set(vec![card]);
        assert_eq!(
            refresh_mounted_sources(&db, &fake).unwrap().online[0].id,
            first.id
        );
    }

    #[test]
    fn anonymous_remembered_card_stays_offline_at_same_path() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        let mut card = mounted("vol", "/Volumes/CARD");
        fake.set(vec![card.clone()]);
        let mut source = refresh_mounted_sources(&db, &fake)
            .unwrap()
            .online
            .remove(0);
        source.platform_volume_id = None;
        db.upsert_referenced_source(&source).unwrap();
        card.platform_volume_id = None;
        fake.set(vec![card]);
        let result = refresh_mounted_sources(&db, &fake).unwrap();
        assert!(result.online.is_empty());
        assert_eq!(result.offline_ids, vec![source.id]);
    }
    #[test]
    fn clone_appearing_during_reconnect_leaves_old_path_offline() {
        struct ChangingProvider(AtomicBool);
        impl MountedSourceProvider for ChangingProvider {
            fn list_mounted_sources(&self) -> Result<Vec<MountedSource>, String> {
                let mut mounts = vec![mounted("vol", "/Volumes/NEW")];
                if self.0.swap(true, Ordering::Relaxed) {
                    mounts.push(mounted("vol", "/Volumes/OLD"));
                }
                Ok(mounts)
            }
        }
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        let fake = FakeProvider::default();
        fake.set(vec![mounted("vol", "/Volumes/OLD")]);
        let old = refresh_mounted_sources(&db, &fake)
            .unwrap()
            .online
            .remove(0);
        assert!(refresh_mounted_sources(&db, &ChangingProvider(AtomicBool::new(false))).is_err());
        let stored = db.list_referenced_sources().unwrap().remove(0);
        assert_eq!(stored.id, old.id);
        assert_eq!(stored.last_mount_path, old.last_mount_path);
        assert!(stored.offline_at.is_some());
    }
}
