use super::db::{map_image_with_file_row, row_opt_u64, sql_opt_u64, Database};
use super::models::{ImageWithFile, ReferencedFile, ReferencedSource, ReferencedSourceKind};
use super::visibility::RejectedVisibility;
use rusqlite::{params, params_from_iter, types::Type, Error, Result};
use std::path::{Component, Path};

pub(crate) const NORMAL_LIBRARY_FILE_PREDICATE: &str = "f.library_member = 1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalFileCandidate {
    pub path: String,
    pub referenced_source: Option<ReferencedSourceAvailability>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferencedSourceAvailability {
    pub id: String,
    pub display_name: String,
    pub offline: bool,
}

fn invalid_source_kind(value: String) -> Error {
    Error::FromSqlConversionFailure(
        4,
        Type::Text,
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unknown referenced source kind: {value}"),
        )
        .into(),
    )
}

fn validate_relative_path(relative_path: &str) -> Result<()> {
    let path = Path::new(relative_path);
    if relative_path.is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(Error::InvalidParameterName(
            "relative_path must remain inside the referenced source".to_string(),
        ));
    }
    Ok(())
}

#[derive(PartialEq)]
struct LinkedOriginal {
    file_id: String,
    relative_path: String,
    image_id: String,
    hash: String,
    path: String,
    missing_at: Option<String>,
    last_seen_at: String,
    last_seen_size: Option<i64>,
    last_seen_mtime: Option<String>,
}

fn linked_originals(conn: &rusqlite::Connection, id: &str) -> Result<Vec<LinkedOriginal>> {
    let mut stmt = conn.prepare(
        "SELECT f.id, r.relative_path, f.image_id, i.sha256_hash, f.path, f.missing_at, f.last_seen_at,
                f.last_seen_size, f.last_seen_mtime
         FROM referenced_files r JOIN image_files f ON f.id = r.image_file_id
         JOIN images i ON i.id = f.image_id WHERE r.source_id = ?1 ORDER BY f.id",
    )?;
    let rows = stmt.query_map([id], |row| {
        Ok(LinkedOriginal {
            file_id: row.get(0)?,
            relative_path: row.get(1)?,
            image_id: row.get(2)?,
            hash: row.get(3)?,
            path: row.get(4)?,
            missing_at: row.get(5)?,
            last_seen_at: row.get(6)?,
            last_seen_size: row.get(7)?,
            last_seen_mtime: row.get(8)?,
        })
    })?;
    rows.collect()
}

#[derive(PartialEq)]
struct OriginalStamp {
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn original_stamp(root: &Path, path: &Path) -> Option<OriginalStamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let resolved = path.canonicalize().ok()?;
    if !resolved.starts_with(root) {
        return None;
    }
    let metadata = resolved.metadata().ok()?;
    metadata.is_file().then_some(OriginalStamp {
        size: metadata.len(),
        modified: metadata.modified().ok()?,
        #[cfg(unix)]
        identity: (
            metadata.dev(),
            metadata.ino(),
            metadata.ctime(),
            metadata.ctime_nsec(),
        ),
    })
}

impl Database {
    pub fn original_file_candidates(&self, image_id: &str) -> Result<Vec<OriginalFileCandidate>> {
        let conn = self.read_connection();
        let mut stmt = conn.prepare(
            "SELECT f.path, rf.source_id, rs.display_name, rs.offline_at
             FROM image_files f
             LEFT JOIN referenced_files rf ON rf.image_file_id = f.id
             LEFT JOIN referenced_sources rs ON rs.id = rf.source_id
             WHERE f.image_id = ?1
               AND (rf.image_file_id IS NULL OR rs.offline_at IS NOT NULL OR f.missing_at IS NULL)
             ORDER BY (rf.image_file_id IS NOT NULL) ASC, (rs.offline_at IS NOT NULL) ASC,
                      (f.missing_at IS NOT NULL) ASC, f.id ASC, rf.source_id ASC",
        )?;
        let candidates = stmt
            .query_map(params![image_id], |row| {
                let source_id: Option<String> = row.get(1)?;
                let referenced_source = source_id
                    .map(|id| {
                        Ok::<ReferencedSourceAvailability, Error>(ReferencedSourceAvailability {
                            id,
                            display_name: row.get(2)?,
                            offline: row.get::<_, Option<String>>(3)?.is_some(),
                        })
                    })
                    .transpose()?;
                Ok(OriginalFileCandidate {
                    path: row.get(0)?,
                    referenced_source,
                })
            })?
            .collect();
        candidates
    }

    pub fn ensure_original_mutation_allowed(&self, image_id: &str) -> Result<()> {
        if self.referenced_source_for_image(image_id)?.is_some() {
            return Err(Error::InvalidParameterName(
                "This original is on a browsed source. Cull will not move, rename, trash, or delete it."
                    .to_string(),
            ));
        }
        Ok(())
    }

    pub fn list_images_in_referenced_folder(
        &self,
        source_id: &str,
        relative_path: &str,
        recursive: bool,
        limit: u32,
        offset: u32,
        include_rejected: bool,
    ) -> Result<Vec<ImageWithFile>> {
        let normalized = relative_path.trim_matches('/');
        let prefix = if normalized.is_empty() {
            String::new()
        } else {
            format!("{normalized}/")
        };
        let sql = format!(
            "SELECT i.id, i.sha256_hash, i.width, i.height, i.format, i.file_size,
                    i.created_at, i.imported_at, f.path,
                    s.star_rating, s.color_label, s.decision, i.source_label, i.ai_prompt,
                    i.raw_metadata, f.missing_at
             FROM referenced_files rf
             JOIN image_files f ON f.id = rf.image_file_id
             JOIN images i ON i.id = f.image_id
             LEFT JOIN selections s ON s.image_id = i.id AND s.project_id = '__global__'
             WHERE rf.source_id = ?1
               AND substr(rf.relative_path, 1, length(?2)) = ?2
               AND (?3 OR instr(substr(rf.relative_path, length(?2) + 1), '/') = 0)
               AND {}
             GROUP BY i.id
             ORDER BY rf.relative_path COLLATE NOCASE
             LIMIT ?4 OFFSET ?5",
            RejectedVisibility::from_include_rejected(include_rejected).sql_predicate()
        );
        let conn = self.read_connection();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![source_id, prefix, recursive, limit, offset],
            map_image_with_file_row,
        )?;
        rows.collect()
    }

    pub fn upsert_referenced_source(&self, source: &ReferencedSource) -> Result<()> {
        Self::write_source(&self.conn.lock(), source)
    }

    fn write_source(conn: &rusqlite::Connection, source: &ReferencedSource) -> Result<()> {
        conn.execute(
            "INSERT INTO referenced_sources (
                id, platform_volume_id, display_name, last_mount_path, source_kind,
                capacity_bytes, recursive_default, settings_json, last_seen_at, offline_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                platform_volume_id = excluded.platform_volume_id,
                display_name = excluded.display_name,
                last_mount_path = excluded.last_mount_path,
                source_kind = excluded.source_kind,
                capacity_bytes = excluded.capacity_bytes,
                recursive_default = excluded.recursive_default,
                settings_json = excluded.settings_json,
                last_seen_at = excluded.last_seen_at,
                offline_at = excluded.offline_at",
            params![
                source.id,
                source.platform_volume_id,
                source.display_name,
                source.last_mount_path,
                source.source_kind.as_str(),
                sql_opt_u64(source.capacity_bytes)?,
                source.recursive_default,
                source.settings_json,
                source.last_seen_at,
                source.offline_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_referenced_sources(&self) -> Result<Vec<ReferencedSource>> {
        Self::read_sources(&self.read_connection())
    }

    fn read_sources(conn: &rusqlite::Connection) -> Result<Vec<ReferencedSource>> {
        let mut stmt = conn.prepare(
            "SELECT id, platform_volume_id, display_name, last_mount_path, source_kind,
                    capacity_bytes, recursive_default, settings_json, last_seen_at, offline_at
             FROM referenced_sources
             ORDER BY display_name COLLATE NOCASE, id",
        )?;
        let sources = stmt
            .query_map([], |row| {
                let source_kind: String = row.get(4)?;
                Ok(ReferencedSource {
                    id: row.get(0)?,
                    platform_volume_id: row.get(1)?,
                    display_name: row.get(2)?,
                    last_mount_path: row.get(3)?,
                    source_kind: ReferencedSourceKind::from_db(&source_kind)
                        .ok_or_else(|| invalid_source_kind(source_kind))?,
                    capacity_bytes: row_opt_u64(row, 5)?,
                    recursive_default: row.get(6)?,
                    settings_json: row.get(7)?,
                    last_seen_at: row.get(8)?,
                    offline_at: row.get(9)?,
                })
            })?
            .collect();
        sources
    }

    pub fn thumbnail_purge_candidates_for_offline_sources(
        &self,
        offline_source_ids: &[String],
    ) -> Result<Vec<String>> {
        if offline_source_ids.is_empty() {
            return Ok(Vec::new());
        }

        let placeholders = std::iter::repeat("?")
            .take(offline_source_ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT DISTINCT f.image_id
             FROM referenced_files rf
             JOIN image_files f ON f.id = rf.image_file_id
             WHERE rf.source_id IN ({placeholders})
               AND NOT EXISTS (
                   SELECT 1 FROM image_files normal
                   WHERE normal.image_id = f.image_id
                     AND normal.library_member = 1
               )
               AND NOT EXISTS (
                   SELECT 1
                   FROM referenced_files online_rf
                   JOIN image_files online_file ON online_file.id = online_rf.image_file_id
                   JOIN referenced_sources online_source ON online_source.id = online_rf.source_id
                   WHERE online_file.image_id = f.image_id
                     AND online_source.offline_at IS NULL
               )
             ORDER BY f.image_id"
        );
        let conn = self.read_connection();
        let mut stmt = conn.prepare(&sql)?;
        let image_ids = stmt
            .query_map(params_from_iter(offline_source_ids.iter()), |row| {
                row.get(0)
            })?
            .collect();
        image_ids
    }

    pub fn attach_referenced_file(
        &self,
        source_id: &str,
        image_file_id: &str,
        relative_path: &str,
    ) -> Result<ReferencedFile> {
        validate_relative_path(relative_path)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO referenced_files (source_id, image_file_id, relative_path)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(source_id, relative_path) DO UPDATE SET
                 image_file_id = excluded.image_file_id",
            params![source_id, image_file_id, relative_path],
        )?;
        Ok(ReferencedFile {
            source_id: source_id.to_string(),
            image_file_id: image_file_id.to_string(),
            relative_path: relative_path.to_string(),
        })
    }

    pub fn referenced_source_for_image(&self, image_id: &str) -> Result<Option<ReferencedSource>> {
        let conn = self.read_connection();
        let mut stmt = conn.prepare(
            "SELECT rs.id, rs.platform_volume_id, rs.display_name, rs.last_mount_path,
                    rs.source_kind, rs.capacity_bytes, rs.recursive_default, rs.settings_json,
                    rs.last_seen_at, rs.offline_at
             FROM referenced_sources rs
             JOIN referenced_files rf ON rf.source_id = rs.id
             JOIN image_files f ON f.id = rf.image_file_id
             WHERE f.image_id = ?1
             ORDER BY rs.id
             LIMIT 1",
        )?;
        let mut rows = stmt.query(params![image_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let source_kind: String = row.get(4)?;
        Ok(Some(ReferencedSource {
            id: row.get(0)?,
            platform_volume_id: row.get(1)?,
            display_name: row.get(2)?,
            last_mount_path: row.get(3)?,
            source_kind: ReferencedSourceKind::from_db(&source_kind)
                .ok_or_else(|| invalid_source_kind(source_kind))?,
            capacity_bytes: row_opt_u64(row, 5)?,
            recursive_default: row.get(6)?,
            settings_json: row.get(7)?,
            last_seen_at: row.get(8)?,
            offline_at: row.get(9)?,
        }))
    }

    pub(crate) fn update_observed_source(
        &self,
        expected: &ReferencedSource,
        next: &ReferencedSource,
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if expected.id != next.id || !Self::read_sources(&tx)?.contains(expected) {
            return Err(Error::InvalidParameterName(
                "catalog changed during refresh".into(),
            ));
        }
        Self::write_source(&tx, next)?;
        tx.commit()
    }

    pub(crate) fn reconnect_referenced_source(
        &self,
        expected: &ReferencedSource,
        next: &ReferencedSource,
        still_mounted: impl FnOnce() -> bool,
    ) -> Result<()> {
        if expected.id != next.id
            || expected.platform_volume_id != next.platform_volume_id
            || expected
                .platform_volume_id
                .as_deref()
                .is_none_or(|id| id.trim().is_empty())
            || expected.source_kind == ReferencedSourceKind::Folder
        {
            return Err(Error::InvalidParameterName(
                "invalid mounted volume identity".into(),
            ));
        }
        let mount = Path::new(next.last_mount_path.as_deref().ok_or(Error::InvalidQuery)?);
        let files = linked_originals(&self.read_connection(), &expected.id)?;

        // No SQLite guard while reading removable media or re-enumerating mounts.
        let root = if files.is_empty() {
            None
        } else {
            mount.canonicalize().ok()
        };
        let mut checks = Vec::with_capacity(files.len());
        for file in &files {
            validate_relative_path(&file.relative_path)?;
            let path = mount.join(&file.relative_path);
            let stamp = root
                .as_deref()
                .and_then(|root| original_stamp(root, &path))
                .filter(|_| {
                    // Retry a transient read failure once. Never retry a content mismatch.
                    let verify =
                        || crate::services::sessions::validate_file_hash(&path, &file.hash);
                    verify().or_else(|_| verify()).unwrap_or(false)
                });
            checks.push((path, stamp));
        }
        let verified: Vec<_> = checks
            .iter()
            .map(|(path, stamp)| {
                stamp.is_some()
                    && *stamp == root.as_deref().and_then(|root| original_stamp(root, path))
            })
            .collect();

        if !still_mounted() {
            return Err(Error::InvalidParameterName(
                "mount changed during reconnect".into(),
            ));
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if !Self::read_sources(&tx)?.contains(expected)
            || linked_originals(&tx, &expected.id)? != files
        {
            return Err(Error::InvalidParameterName(
                "catalog changed during reconnect".into(),
            ));
        }
        {
            // Invalidate the scanner's size/mtime shortcut on a failed check.
            // A later rescan must hash the file before restoring availability.
            let mut update = tx.prepare(
                "UPDATE image_files SET path = ?1,
                 last_seen_size = CASE WHEN ?2 THEN last_seen_size END,
                 last_seen_mtime = CASE WHEN ?2 THEN last_seen_mtime END,
                 missing_at = CASE WHEN ?2 THEN NULL ELSE COALESCE(missing_at, ?3) END,
                 last_seen_at = CASE WHEN ?2 THEN ?3 ELSE last_seen_at END WHERE id = ?4",
            )?;
            let mut mirror = tx.prepare(
                "UPDATE media_files SET (path, missing_at, last_seen_at, last_seen_size, last_seen_mtime) =
                 (SELECT path, missing_at, last_seen_at, last_seen_size, last_seen_mtime
                  FROM image_files WHERE id = ?1) WHERE id = 'mf_' || ?1",
            )?;
            for ((file, (path, _)), available) in files.iter().zip(checks).zip(verified) {
                update.execute(params![
                    path.to_string_lossy(),
                    available,
                    next.last_seen_at,
                    file.file_id
                ])?;
                mirror.execute([&file.file_id])?;
            }
        }
        Self::write_source(&tx, next)?;
        tx.commit()
    }

    pub fn remove_referenced_source(&self, source_id: &str) -> Result<Vec<String>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let linked = {
            let mut stmt = tx.prepare(
                "SELECT rf.image_file_id, f.image_id, f.library_member
                 FROM referenced_files rf
                 JOIN image_files f ON f.id = rf.image_file_id
                 WHERE rf.source_id = ?1",
            )?;
            let files = stmt
                .query_map(params![source_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>>>()?;
            files
        };
        tx.execute(
            "DELETE FROM referenced_sources WHERE id = ?1",
            params![source_id],
        )?;
        for (file_id, _, library_member) in &linked {
            if !library_member {
                tx.execute("DELETE FROM image_files WHERE id = ?1", params![file_id])?;
            }
        }

        let mut orphaned = Vec::new();
        for (_, image_id, library_member) in linked {
            if library_member {
                continue;
            }
            let remaining: i64 = tx.query_row(
                "SELECT COUNT(*) FROM image_files WHERE image_id = ?1",
                params![image_id],
                |row| row.get(0),
            )?;
            if remaining == 0 && !orphaned.contains(&image_id) {
                tx.execute("DELETE FROM images WHERE id = ?1", params![image_id])?;
                orphaned.push(image_id);
            }
        }
        tx.commit()?;
        Ok(orphaned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use tempfile::tempdir;

    fn test_db() -> (tempfile::TempDir, Database) {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("cull.db")).unwrap();
        (dir, db)
    }

    fn sample_source() -> ReferencedSource {
        ReferencedSource {
            id: "source-1".into(),
            platform_volume_id: Some("volume-uuid-1".into()),
            display_name: "UNTITLED".into(),
            last_mount_path: Some("/Volumes/UNTITLED".into()),
            source_kind: ReferencedSourceKind::SdCard,
            capacity_bytes: Some(64_000_000_000),
            recursive_default: false,
            settings_json: "{}".into(),
            last_seen_at: "2026-08-30T10:00:00Z".into(),
            offline_at: None,
        }
    }

    fn insert_image_file(db: &Database, image_id: &str, file_id: &str, path: &str) {
        let conn = db.conn.lock();
        conn.execute(
            "INSERT INTO images (id, sha256_hash, width, height, format, file_size, created_at, imported_at)
             VALUES (?1, ?2, 100, 100, 'jpg', 10, datetime('now'), datetime('now'))",
            params![image_id, format!("hash-{image_id}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO image_files (id, image_id, path, last_seen_at)
             VALUES (?1, ?2, ?3, '2026-08-30')",
            params![file_id, image_id, path],
        )
        .unwrap();
    }

    fn mark_browse_only(db: &Database, file_id: &str) {
        let conn = db.conn.lock();
        conn.execute(
            "UPDATE image_files SET library_member = 0 WHERE id = ?1",
            params![file_id],
        )
        .unwrap();
    }

    #[test]
    fn migration_27_upgrades_a_full_version_26_database() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("cull.db");
        drop(Database::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE referenced_files;
             DROP TABLE referenced_sources;
             DELETE FROM schema_migrations WHERE version = 27;
             DELETE FROM schema_migration_steps WHERE version = 27;
             PRAGMA user_version = 26;",
        )
        .unwrap();
        drop(conn);

        let db = Database::open(&path).unwrap();
        let conn = db.conn.lock();
        for name in [
            "referenced_sources",
            "referenced_files",
            "idx_referenced_sources_mount_path",
            "idx_referenced_files_source",
            "idx_referenced_files_image_file",
        ] {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
                    params![name],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "missing schema object {name}");
        }
    }

    #[test]
    fn referenced_source_round_trips() {
        let (_dir, db) = test_db();
        let source = sample_source();
        db.upsert_referenced_source(&source).unwrap();
        assert_eq!(db.list_referenced_sources().unwrap(), vec![source]);
    }

    #[test]
    fn original_file_candidates_prefer_normal_rows_before_referenced_rows() {
        let (_dir, db) = test_db();
        let normal_path = "/library/normal.jpg";
        let referenced_path = "/Volumes/UNTITLED/referenced.jpg";
        insert_image_file(&db, "image-1", "z-normal", normal_path);
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO image_files (id, image_id, path, last_seen_at)
                 VALUES ('a-referenced', 'image-1', ?1, '2026-08-30')",
                params![referenced_path],
            )
            .unwrap();
        }
        db.upsert_referenced_source(&sample_source()).unwrap();
        db.attach_referenced_file("source-1", "a-referenced", "referenced.jpg")
            .unwrap();

        assert_eq!(
            db.original_file_candidates("image-1").unwrap(),
            vec![
                OriginalFileCandidate {
                    path: normal_path.to_string(),
                    referenced_source: None,
                },
                OriginalFileCandidate {
                    path: referenced_path.to_string(),
                    referenced_source: Some(ReferencedSourceAvailability {
                        id: "source-1".to_string(),
                        display_name: "UNTITLED".to_string(),
                        offline: false,
                    }),
                },
            ]
        );
    }

    #[test]
    fn reconnect_updates_paths_without_losing_image_identity_or_review() {
        let (_dir, db) = test_db();
        let source = sample_source();
        db.upsert_referenced_source(&source).unwrap();
        insert_image_file(
            &db,
            "image-1",
            "file-1",
            "/Volumes/UNTITLED/DCIM/100CANON/IMG_0001.JPG",
        );
        mark_browse_only(&db, "file-1");
        db.attach_referenced_file("source-1", "file-1", "DCIM/100CANON/IMG_0001.JPG")
            .unwrap();
        db.set_decision("image-1", "accept").unwrap();

        let mut next = source.clone();
        next.last_mount_path = Some(_dir.path().to_string_lossy().into_owned());
        next.last_seen_at = "2026-08-30T11:00:00Z".into();
        db.reconnect_referenced_source(&source, &next, || true)
            .unwrap();

        let conn = db.conn.lock();
        let (path, image_id): (String, String) = conn
            .query_row(
                "SELECT path, image_id FROM image_files WHERE id = 'file-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            Path::new(&path),
            _dir.path().join("DCIM/100CANON/IMG_0001.JPG")
        );
        assert_eq!(image_id, "image-1");
        let decision: String = conn
            .query_row(
                "SELECT decision FROM selections WHERE image_id = 'image-1' AND project_id = '__global__'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(decision, "accept");
    }

    #[test]
    fn remount_only_restores_verified_originals() {
        use sha2::{Digest, Sha256};
        let (dir, db) = test_db();
        let mut source = sample_source();
        source.offline_at = Some("offline".into());
        db.upsert_referenced_source(&source).unwrap();
        for name in ["valid", "absent", "swapped", "gone"] {
            insert_image_file(&db, name, name, &format!("/old/{name}"));
            db.attach_referenced_file(&source.id, name, name).unwrap();
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE images SET sha256_hash=?1 WHERE id=?2",
                params![hex::encode(Sha256::digest(name.as_bytes())), name],
            )
            .unwrap();
            if name != "gone" {
                conn.execute(
                    "UPDATE image_files SET missing_at='old' WHERE id=?1",
                    [name],
                )
                .unwrap();
            }
        }
        db.conn.lock().execute_batch(
            "UPDATE image_files SET last_seen_size=7, last_seen_mtime='same' WHERE id='swapped';
             INSERT INTO media_assets (id,media_type,primary_image_id,sha256_hash,format,file_size,created_at,imported_at)
             SELECT 'asset','image',id,sha256_hash,format,file_size,created_at,imported_at FROM images WHERE id='swapped';
             INSERT INTO media_files (id,media_asset_id,path,last_seen_at)
             VALUES ('mf_swapped','asset','/old/swapped','2026-08-30');"
        ).unwrap();
        std::fs::write(dir.path().join("valid"), "valid").unwrap();
        std::fs::write(dir.path().join("swapped"), "changed").unwrap();
        assert!(
            db.original_file_candidates("absent").unwrap()[0]
                .referenced_source
                .as_ref()
                .unwrap()
                .offline
        );
        let mut next = source.clone();
        next.last_mount_path = Some(dir.path().to_string_lossy().into_owned());
        next.offline_at = None;
        next.last_seen_at = "now".into();
        db.reconnect_referenced_source(&source, &next, || true)
            .unwrap();
        assert_eq!(db.list_referenced_sources().unwrap(), vec![next]);
        assert_eq!(db.original_file_candidates("valid").unwrap().len(), 1);
        for name in ["absent", "swapped", "gone"] {
            assert!(db.original_file_candidates(name).unwrap().is_empty());
            let (missing, seen): (String, String) = db
                .conn
                .lock()
                .query_row(
                    "SELECT missing_at,last_seen_at FROM image_files WHERE id=?1",
                    [name],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(missing, if name == "gone" { "now" } else { "old" });
            assert_eq!(seen, "2026-08-30");
        }
        let mirrored: String = db
            .conn
            .lock()
            .query_row(
                "SELECT m.path FROM media_files m JOIN image_files f ON m.id='mf_' || f.id
             WHERE f.id='swapped' AND m.path=f.path AND m.missing_at=f.missing_at
             AND f.last_seen_mtime IS NULL AND f.last_seen_size IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(Path::new(&mirrored), dir.path().join("swapped"));
        assert_eq!(
            std::fs::read(dir.path().join("swapped")).unwrap(),
            b"changed"
        );
    }

    #[test]
    fn stale_reconnect_cannot_overwrite_concurrent_edits() {
        let (dir, db) = test_db();
        let source = sample_source();
        db.upsert_referenced_source(&source).unwrap();
        insert_image_file(&db, "image", "file", "/old/file");
        db.attach_referenced_file(&source.id, "file", "file")
            .unwrap();
        let mut next = source.clone();
        next.last_mount_path = Some(dir.path().to_string_lossy().into_owned());
        assert!(db
            .reconnect_referenced_source(&source, &next, || false)
            .is_err());
        assert!(db
            .reconnect_referenced_source(&source, &next, || {
                db.conn
                    .try_lock()
                    .unwrap()
                    .execute("UPDATE image_files SET path='/edited' WHERE id='file'", [])
                    .unwrap();
                true
            })
            .is_err());
        assert_eq!(db.list_referenced_sources().unwrap(), vec![source]);
        assert_eq!(
            db.original_file_candidates("image").unwrap()[0].path,
            "/edited"
        );
    }

    #[test]
    fn stale_observation_cannot_resurrect_a_removed_source() {
        let (_dir, db) = test_db();
        let source = sample_source();
        db.upsert_referenced_source(&source).unwrap();
        db.conn
            .lock()
            .execute("DELETE FROM referenced_sources WHERE id=?1", [&source.id])
            .unwrap();
        let mut next = source.clone();
        next.offline_at = Some("now".into());
        assert!(db.update_observed_source(&source, &next).is_err());
        assert!(db.list_referenced_sources().unwrap().is_empty());
    }

    #[test]
    fn attach_rejects_paths_that_escape_the_source() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(&db, "image-1", "file-1", "/tmp/image.jpg");
        assert!(db
            .attach_referenced_file("source-1", "file-1", "../image.jpg")
            .is_err());
        assert!(db
            .attach_referenced_file("source-1", "file-1", "/tmp/image.jpg")
            .is_err());
    }

    #[test]
    fn referenced_originals_are_protected_from_file_mutation_commands() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(&db, "image-1", "file-1", "/Volumes/UNTITLED/DCIM/image.jpg");
        db.attach_referenced_file("source-1", "file-1", "DCIM/image.jpg")
            .unwrap();
        let error = db.ensure_original_mutation_allowed("image-1").unwrap_err();
        assert!(error
            .to_string()
            .contains("will not move, rename, trash, or delete"));
        assert!(db
            .ensure_original_mutation_allowed("not-referenced")
            .is_ok());
    }

    #[test]
    fn referenced_only_images_are_not_permanent_library_members() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(
            &db,
            "image-1",
            "file-1",
            "/Volumes/UNTITLED/DCIM/100CANON/IMG_0001.JPG",
        );
        mark_browse_only(&db, "file-1");
        db.attach_referenced_file("source-1", "file-1", "DCIM/100CANON/IMG_0001.JPG")
            .unwrap();

        assert!(db
            .list_images_with_visibility(20, 0, true)
            .unwrap()
            .is_empty());
        assert_eq!(db.image_count_with_visibility(true).unwrap(), 0);
        assert!(db
            .evaluate_smart_collection(
                r#"{"type":"rule","field":"imported_at","op":"last_n_days","value":7.0}"#
            )
            .unwrap()
            .is_empty());
        assert_eq!(
            db.list_images_in_referenced_folder("source-1", "", true, 20, 0, true)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn normal_file_keeps_a_referenced_image_in_permanent_scopes() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(
            &db,
            "image-1",
            "file-1",
            "/Volumes/UNTITLED/DCIM/100CANON/IMG_0001.JPG",
        );
        mark_browse_only(&db, "file-1");
        db.attach_referenced_file("source-1", "file-1", "DCIM/100CANON/IMG_0001.JPG")
            .unwrap();
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO image_files (id, image_id, path, last_seen_at)
                 VALUES ('kept-file', 'image-1', '/Pictures/kept.jpg', '2026-08-30')",
                [],
            )
            .unwrap();
        }

        let all_images = db.list_images_with_visibility(20, 0, true).unwrap();
        assert_eq!(all_images.len(), 1);
        assert_eq!(all_images[0].path, "/Pictures/kept.jpg");

        let recent_imports = db
            .evaluate_smart_collection(
                r#"{"type":"rule","field":"imported_at","op":"last_n_days","value":7.0}"#,
            )
            .unwrap();
        assert_eq!(recent_imports.len(), 1);
        assert_eq!(recent_imports[0].path, "/Pictures/kept.jpg");
    }

    #[test]
    fn offline_thumbnail_purge_keeps_normal_and_online_references() {
        let (_dir, db) = test_db();
        let source_1 = sample_source();
        let source_2 = ReferencedSource {
            id: "source-2".into(),
            platform_volume_id: Some("volume-uuid-2".into()),
            display_name: "SECOND CARD".into(),
            last_mount_path: Some("/Volumes/SECOND".into()),
            ..sample_source()
        };
        db.upsert_referenced_source(&source_1).unwrap();
        db.upsert_referenced_source(&source_2).unwrap();

        insert_image_file(
            &db,
            "referenced-only",
            "referenced-only-file",
            "/Volumes/UNTITLED/referenced-only.jpg",
        );
        mark_browse_only(&db, "referenced-only-file");
        db.attach_referenced_file("source-1", "referenced-only-file", "referenced-only.jpg")
            .unwrap();

        insert_image_file(
            &db,
            "also-online",
            "also-online-file",
            "/Volumes/UNTITLED/also-online.jpg",
        );
        mark_browse_only(&db, "also-online-file");
        db.attach_referenced_file("source-1", "also-online-file", "also-online.jpg")
            .unwrap();
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO image_files (id, image_id, path, last_seen_at)
                 VALUES ('also-online-file-source-2', 'also-online', '/Volumes/SECOND/also-online.jpg', '2026-08-30')",
                [],
            )
            .unwrap();
        }
        mark_browse_only(&db, "also-online-file-source-2");
        db.attach_referenced_file("source-2", "also-online-file-source-2", "also-online.jpg")
            .unwrap();

        insert_image_file(
            &db,
            "mixed",
            "mixed-referenced-file",
            "/Volumes/UNTITLED/mixed.jpg",
        );
        mark_browse_only(&db, "mixed-referenced-file");
        db.attach_referenced_file("source-1", "mixed-referenced-file", "mixed.jpg")
            .unwrap();
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO image_files (id, image_id, path, last_seen_at)
                 VALUES ('mixed-normal-file', 'mixed', '/Pictures/mixed.jpg', '2026-08-30')",
                [],
            )
            .unwrap();
        }

        let mut offline_source = source_1;
        offline_source.offline_at = Some("2026-09-01T10:00:00Z".into());
        db.upsert_referenced_source(&offline_source).unwrap();

        assert_eq!(
            db.thumbnail_purge_candidates_for_offline_sources(&["source-1".into()])
                .unwrap(),
            vec!["referenced-only".to_string()]
        );
    }

    #[test]
    fn offline_thumbnail_purge_keeps_a_referenced_file_promoted_to_the_library() {
        let (_dir, db) = test_db();
        let mut source = sample_source();
        source.offline_at = Some("2026-09-01T10:00:00Z".into());
        db.upsert_referenced_source(&source).unwrap();
        insert_image_file(
            &db,
            "promoted",
            "same-file",
            "/Volumes/UNTITLED/promoted.jpg",
        );
        db.attach_referenced_file("source-1", "same-file", "promoted.jpg")
            .unwrap();

        assert!(db
            .thumbnail_purge_candidates_for_offline_sources(&["source-1".into()])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn scoped_library_browsing_excludes_referenced_files_in_all_or_branches() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(
            &db,
            "referenced-image",
            "referenced-file",
            "/Volumes/UNTITLED/DCIM/IMG_0001.JPG",
        );
        mark_browse_only(&db, "referenced-file");
        db.attach_referenced_file("source-1", "referenced-file", "DCIM/IMG_0001.JPG")
            .unwrap();
        insert_image_file(&db, "kept-image", "kept-file", "/Pictures/kept.jpg");

        let images = db
            .list_images_in_scope(
                &["/Volumes/UNTITLED".to_string(), "/Pictures".to_string()],
                &[],
                &[],
                20,
                0,
            )
            .unwrap();

        assert_eq!(images.len(), 1);
        assert_eq!(images[0].path, "/Pictures/kept.jpg");
    }

    #[test]
    fn removing_source_removes_only_its_file_references() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(&db, "orphan", "external-file", "/Volumes/UNTITLED/a.jpg");
        insert_image_file(&db, "shared", "external-shared", "/Volumes/UNTITLED/b.jpg");
        mark_browse_only(&db, "external-file");
        mark_browse_only(&db, "external-shared");
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO image_files (id, image_id, path, last_seen_at) VALUES ('local-shared', 'shared', '/Pictures/b.jpg', '2026-08-30')",
                [],
            )
            .unwrap();
        }
        db.attach_referenced_file("source-1", "external-file", "a.jpg")
            .unwrap();
        db.attach_referenced_file("source-1", "external-shared", "b.jpg")
            .unwrap();

        let orphaned = db.remove_referenced_source("source-1").unwrap();
        assert_eq!(orphaned, vec!["orphan"]);
        let conn = db.conn.lock();
        let shared_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM images WHERE id = 'shared'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(shared_count, 1);
    }

    #[test]
    fn removing_source_keeps_a_same_path_file_that_was_promoted_to_library_membership() {
        let (_dir, db) = test_db();
        db.upsert_referenced_source(&sample_source()).unwrap();
        insert_image_file(
            &db,
            "promoted",
            "same-file",
            "/Volumes/UNTITLED/promoted.jpg",
        );
        db.attach_referenced_file("source-1", "same-file", "promoted.jpg")
            .unwrap();

        assert!(db.remove_referenced_source("source-1").unwrap().is_empty());
        let conn = db.conn.lock();
        let image_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM images WHERE id = 'promoted'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let file_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM image_files WHERE id = 'same-file' AND library_member = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(image_count, 1);
        assert_eq!(file_count, 1);
    }
}
