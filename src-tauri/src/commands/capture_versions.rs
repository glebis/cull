//! Only bind local JPEGs actually enumerated under this Session's Output.
//! Never dereference a URL from a sidecar, even when it points at a local file.
use crate::db_core::db::Database;
use anyhow::{ensure, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Doc {
    #[serde(rename = "E", default)]
    fields: Vec<Entry>,
    #[serde(rename = "VAR", default)]
    variants: Vec<Variant>,
}
#[derive(Deserialize)]
struct Variant {
    #[serde(rename = "E", default)]
    fields: Vec<Entry>,
    #[serde(rename = "AL", default)]
    applied: Option<Block>,
    #[serde(rename = "SL", default)]
    styles: Vec<Block>,
    #[serde(rename = "DL", default)]
    defaults: Option<Block>,
    #[serde(rename = "PHS", default)]
    history: Option<History>,
    #[serde(rename = "RLS", default)]
    retouch: Option<Retouch>,
}
#[derive(Deserialize)]
struct Retouch {
    #[serde(rename = "RL", default)]
    layers: Vec<Block>,
}
#[derive(Deserialize)]
struct History {
    #[serde(rename = "PH", default)]
    records: Vec<Block>,
}
#[derive(Deserialize)]
struct Block {
    #[serde(rename = "E", default)]
    fields: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "@K")]
    key: String,
    #[serde(rename = "@V", default)]
    value: String,
}
fn field<'a>(fields: &'a [Entry], key: &str) -> Option<&'a str> {
    let mut it = fields.iter().filter(|e| e.key == key);
    let f = it.next()?;
    (it.next().is_none() && f.value.len() < 4096).then_some(f.value.as_str())
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Versions {
    pub edits: BTreeMap<String, String>,
    pub exports: Vec<Export>,
    pub issues: Vec<String>,
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masks: Option<super::capture_masks::Masks>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Export {
    pub path: PathBuf,
    pub digest: String,
    pub date: f64,
}
// A q100 sRGB GFX100 JPEG can exceed 58 MiB.
const MAX: u64 = 96 * 1024 * 1024;

fn match_output(value: &str, root: &Path, outputs: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    if !value.starts_with("file:///")
        || value.contains('\\')
        || value.contains("..")
        || value.to_lowercase().contains("%2e")
    {
        return None;
    }
    let url = tauri::Url::parse(value).ok()?;
    if url.host().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    let recorded = url.to_file_path().ok()?;
    let components: Vec<_> = recorded.iter().collect();
    let k = components.iter().position(|v| *v == "Output")?;
    let relative: PathBuf = components[k..].iter().collect();
    let candidate = root.join(relative);
    outputs.contains(&candidate).then_some(candidate)
}

fn jpeg(path: &Path, root: &Path) -> Result<Vec<u8>> {
    ensure!(
        path.starts_with(root.join("Output")) && fs::canonicalize(path)? == path,
        "Export path changed"
    );
    let meta = fs::metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= MAX,
        "Unsupported export size"
    );
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len() && bytes.starts_with(&[255, 216, 255]),
        "Invalid JPEG"
    );
    let (w, h) = image::image_dimensions(path)?;
    ensure!(
        u64::from(w) * u64::from(h) <= 120_000_000,
        "Oversized export"
    );
    Ok(bytes)
}
fn extract_local(
    doc: &Doc,
    v: &Variant,
    al: &Block,
    bytes: &[u8],
    path: Option<&Path>,
) -> Result<super::capture_masks::Masks> {
    use anyhow::Context;
    let dl = &v.defaults.as_ref().context("Missing defaults")?.fields;
    ensure!(
        field(&doc.fields, "Width") == Some("11648")
            && field(&doc.fields, "Height") == Some("8736")
            && field(dl, "Rotation") == Some("0")
            && field(dl, "Flip") == Some("0")
            && !al
                .fields
                .iter()
                .any(|e| matches!(e.key.as_str(), "Flip" | "Rotation")
                    || e.key.starts_with("Keystone")),
        "Unsupported orientation"
    );
    let list = &v.retouch.as_ref().context("No layer list")?.layers;
    ensure!(list.len() == 1, "Multiple retouch subjects");
    let amount = |key: &str, fallback: f32| -> Result<f32> {
        if !al.fields.iter().any(|e| e.key == key) {
            return Ok(fallback);
        }
        let x = field(&al.fields, key)
            .context("Ambiguous setting")?
            .parse::<f32>()?;
        ensure!((0.0..=100.0).contains(&x), "Invalid retouch amount");
        Ok(x)
    };
    let amounts = [
        amount("RetouchingTeethWhiteningDesaturation", 0.)?,
        amount("RetouchingTeethWhiteningBrightness", 0.)?,
        amount("RetouchingSkinEveningAmount", 0.)?,
        amount("RetouchingOpacity", 100.)?,
    ];
    let layer = |name: &str, on: bool| -> Result<Option<(String, [usize; 4])>> {
        if !on {
            return Ok(None);
        }
        let f = &list[0].fields;
        let uuid = field(f, &format!("{name}MaskUUID")).context("Missing mask ID")?;
        let crop = field(f, &format!("{name}MaskCrop")).context("Missing mask bounds")?;
        let rect = crop
            .split(';')
            .map(str::parse::<usize>)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some((
            uuid.to_string(),
            rect.try_into()
                .map_err(|_| anyhow::anyhow!("Invalid mask crop"))?,
        )))
    };
    let keys = [
        layer("TeethWhitening", amounts[0] > 0. || amounts[1] > 0.)?,
        layer("SkinEvening", amounts[2] > 0.)?,
    ];
    super::capture_masks::read(path.context("No verified mask file")?, bytes, amounts, keys)
}

#[cfg(test)]
fn extract(bytes: &[u8], root: &Path, outputs: &BTreeSet<PathBuf>) -> Result<Versions> {
    extract_with_mask(bytes, root, outputs, None)
}
pub(super) fn extract_with_mask(
    bytes: &[u8],
    root: &Path,
    outputs: &BTreeSet<PathBuf>,
    mask: Option<&Path>,
) -> Result<Versions> {
    let doc: Doc = quick_xml::de::from_reader(bytes)?;
    let mut out = Versions {
        root: root.into(),
        ..Default::default()
    };
    if doc.variants.len() != 1 {
        out.issues
            .push("Multiple or unknown variants. Automatic edits and links skipped.".into());
        return Ok(out);
    }
    let v = &doc.variants[0];
    let mut add = |fields: &[Entry], keys: &[&str]| {
        for key in keys {
            if let Some(value) = field(fields, key) {
                out.edits.insert(key.to_string(), value.into());
            }
        }
    };
    if let Some(al) = &v.applied {
        add(
            &al.fields,
            &[
                "Exposure",
                "Vignetting",
                "Shadow",
                "Highlight",
                "TargetHighlight",
                "Midtone",
                "GradationCurve",
            ],
        );
        if al.fields.iter().any(|e| e.key.starts_with("Retouching")) {
            match extract_local(&doc,v,al,bytes,mask){
                Ok(local)=>{
                    out.masks=Some(local);
                    out.issues.push("Optional Cull retouch uses sampled mask anchors. Inspect the mask before export.".into());
                }
                Err(_)=>out.issues.push("Unavailable or unsupported local masks. Original retouch remains in Capture One.".into()),
            }
            if al.fields.iter().any(|e| {
                e.key.starts_with("Retouching")
                    && !matches!(
                        e.key.as_str(),
                        "RetouchingSkinEveningAmount"
                            | "RetouchingTeethWhiteningBrightness"
                            | "RetouchingTeethWhiteningDesaturation"
                            | "RetouchingOpacity"
                    )
            }) {
                out.issues.push("Other retouching, including spot removal and contouring, stays in Capture One.".into());
            }
        }
        if field(&al.fields, "Crop").is_some() {
            if v.defaults
                .as_ref()
                .and_then(|b| field(&b.fields, "Rotation"))
                == Some("0")
                && !al
                    .fields
                    .iter()
                    .any(|e| e.key == "Rotation" || e.key.starts_with("Keystone"))
            {
                add(&al.fields, &["Crop"]);
                add(&doc.fields, &["Width", "Height"]);
            } else {
                out.issues
                    .push("Rotated or transformed crop skipped.".into())
            }
        }
    }
    if v.styles.len() == 1 && !out.edits.contains_key("GradationCurve") {
        if let Some(curve) = field(&v.styles[0].fields, "GradationCurve") {
            out.edits.insert("GradationCurve".into(), curve.into());
        }
    }
    if let Some(history) = &v.history {
        ensure!(history.records.len() <= 256, "Too many export records");
        if field(&v.fields, "UUID").is_none() {
            out.issues
                .push("Unidentified variant. Exports skipped.".into());
            return Ok(out);
        }
        let mut seen = BTreeSet::new();
        for record in &history.records {
            let found = (|| -> Option<Export> {
                let path = match_output(field(&record.fields, "URL")?, root, outputs)?;
                let date = field(&record.fields, "Date")?.parse::<f64>().ok()?;
                let time = fs::metadata(&path)
                    .ok()?
                    .modified()
                    .ok()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_secs_f64();
                if !date.is_finite() || (time - date).abs() > 2.0 || !seen.insert(path.clone()) {
                    return None;
                }
                let bytes = jpeg(&path, root).ok()?;
                Some(Export {
                    path,
                    digest: hex::encode(Sha256::digest(bytes)),
                    date,
                })
            })();
            if let Some(e) = found {
                out.exports.push(e)
            } else {
                out.issues
                    .push("Missing, unsupported or unverified export skipped.".into());
            }
        }
    }
    out.exports.sort_by(|a, b| b.date.total_cmp(&a.date));
    Ok(out)
}

pub(super) fn fetch(db: &Database, collection: &str, image_id: &str) -> Result<Versions> {
    let raw:String=db.conn.lock().query_row("SELECT value FROM image_metadata m JOIN collection_items c ON m.image_id=c.image_id WHERE m.image_id=?1 AND c.collection_id=?2 AND m.key='c1.versions' AND m.source=?2",params![image_id,collection],|r|r.get(0))?;
    let v: Versions = serde_json::from_str(&raw)?;
    ensure!(
        collection
            == format!(
                "capture-one-{}",
                hex::encode(Sha256::digest(v.root.to_string_lossy().as_bytes()))
            ),
        "Wrong session"
    );
    Ok(v)
}
// A gallery index is not stable across reimport. Bind the exact local file
// (including its bytes) without persisting an absolute path in the recipe.
fn reference_id(root: &Path, item: &Export) -> String {
    let mut hash = Sha256::new();
    hash.update(
        item.path
            .strip_prefix(root)
            .unwrap_or(&item.path)
            .as_os_str()
            .as_encoded_bytes(),
    );
    hash.update([0]);
    hash.update(item.digest.as_bytes());
    hex::encode(hash.finalize())
}

fn verified_reference(v: &Versions, id: &str) -> Result<Vec<u8>> {
    let item = v
        .exports
        .iter()
        .find(|e| reference_id(&v.root, e) == id)
        .ok_or_else(|| anyhow::anyhow!("Export unavailable. Reopen this frame."))?;
    let bytes = jpeg(&item.path, &v.root)?;
    ensure!(
        hex::encode(Sha256::digest(&bytes)) == item.digest,
        "Export changed. Import again to verify."
    );
    Ok(bytes)
}

#[tauri::command]
pub async fn capture_versions(
    state: tauri::State<'_, crate::AppState>,
    collection: String,
    image_id: String,
) -> Result<serde_json::Value, String> {
    let v = fetch(&state.db, &collection, &image_id).map_err(|e| e.to_string())?;
    let saved: Option<String> = state
        .db
        .conn
        .lock()
        .query_row(
            "SELECT value FROM image_metadata WHERE image_id=?1 AND key='c1.draft' AND source=?2",
            params![image_id, collection],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let labels: Vec<_> = v
        .exports
        .iter()
        .map(|x| {
            let label = x
                .path
                .strip_prefix(&v.root)
                .unwrap_or(&x.path)
                .to_string_lossy();
            serde_json::json!({"label":label,"id":reference_id(&v.root,x)})
        })
        .collect();
    Ok(
        serde_json::json!({"saved":saved,"edits":v.edits,"exports":labels,"issues":v.issues,"masks":v.masks}),
    )
}
#[tauri::command]
pub async fn capture_reference(
    state: tauri::State<'_, crate::AppState>,
    collection: String,
    image_id: String,
    reference_id: String,
) -> Result<tauri::ipc::Response, String> {
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<tauri::ipc::Response> {
        let v = fetch(&db, &collection, &image_id)?;
        let bytes = verified_reference(&v, &reference_id)?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_capture_draft(
    state: tauri::State<'_, crate::AppState>,
    collection: String,
    image_id: String,
    recipe: String,
    previous: Option<String>,
) -> Result<(), String> {
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || {
        store_draft(&db, &collection, &image_id, &recipe, previous.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

fn store_draft(
    db: &Database,
    collection: &str,
    image_id: &str,
    recipe: &str,
    previous: Option<&str>,
) -> Result<()> {
    ensure!(recipe.len() <= 196608, "Invalid recipe");
    let parsed: serde_json::Value = serde_json::from_str(recipe)?;
    ensure!(
        parsed["adjust"].is_object() && parsed["crop"].is_array(),
        "Invalid recipe"
    );
    let v = fetch(db, collection, image_id)?;
    if parsed.get("captureBase").is_some()
        || parsed.get("retouch").is_some()
        || parsed.get("captureRetouch").is_some()
        || parsed.get("captureColor").is_some()
    {
        let recipe = super::capture_pixels::Recipe::read(recipe)?;
        super::capture_masks::prepare(
            &v,
            &recipe,
            super::capture_pixels::Frame::camera(11648, 8736, true),
        )?;
    }
    if let Some(token) = parsed.get("captureReferenceId") {
        let id = token
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid reference"))?;
        let old = previous.and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        // A new match needs a live, verified reference. An existing draft
        // remains independently editable after the reference goes offline.
        if old.as_ref().and_then(|d| d["captureReferenceId"].as_str()) != Some(id) {
            verified_reference(&v, id)?;
        }
    }
    let conn = db.conn.lock();
    let count = if let Some(old) = previous {
        conn.execute(
            "UPDATE image_metadata SET value=?1 WHERE image_id=?2 AND key='c1.draft' AND source=?3 AND value=?4",
            params![recipe,image_id,collection,old],
        )?
    } else {
        conn.execute(
            "INSERT INTO image_metadata(image_id,key,value,source) VALUES(?1,'c1.draft',?2,?3)
             ON CONFLICT(image_id,key,source) DO NOTHING",
            params![image_id, recipe, collection],
        )?
    };
    ensure!(
        count == 1,
        "Another edit was saved. Reopen this frame before saving."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_history() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("Output/sub folder/a.jpg");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::RgbImage::new(4, 4).save(&file).unwrap();
        let list = BTreeSet::from([file.clone()]);
        for bad in [
            "https://example.com/Output/sub%20folder/a.jpg",
            "file:///tmp/Output/../sub%20folder/a.jpg",
            "file:///tmp/Output/x/a.jpg",
            "file:///tmp/Output/%2E%2E/sub%20folder/a.jpg",
        ] {
            assert!(match_output(bad, &root, &list).is_none());
        }
        let xml = |date: f64| {
            format!(
                r#"<IMG><VAR><E K="UUID" V="one"/><AL><E K="Exposure" V="0.5"/></AL><PHS><PH><E K="URL" V="file:///old/Output/sub%20folder/a.jpg"/><E K="Date" V="{date}"/></PH></PHS></VAR></IMG>"#
            )
        };
        let v = extract(
            xml(fs::metadata(&file)
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs_f64())
            .as_bytes(),
            &root,
            &list,
        )
        .unwrap();
        assert_eq!(v.exports.len(), 1);
        assert_eq!(v.edits["Exposure"], "0.5");
        assert!(extract(xml(1.).as_bytes(), &root, &list)
            .unwrap()
            .exports
            .is_empty());
        assert!(extract(b"<IMG><VAR/><VAR/></IMG>", &root, &list)
            .unwrap()
            .edits
            .is_empty());
    }
    #[test]
    fn exact_reference_survives_reorder_but_rejects_replaced_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir(root.join("Output")).unwrap();
        let make = |name: &str| {
            let path = root.join("Output").join(name);
            image::RgbImage::new(8, 8).save(&path).unwrap();
            let digest = hex::encode(Sha256::digest(fs::read(&path).unwrap()));
            Export {
                path,
                digest,
                date: 1.0,
            }
        };
        let mut v = Versions {
            exports: vec![make("a.jpg"), make("b.jpg")],
            root: root.clone(),
            ..Default::default()
        };
        let id = reference_id(&root, &v.exports[0]);
        assert_ne!(id, reference_id(&root, &v.exports[1]));
        v.exports.reverse();
        assert!(verified_reference(&v, &id).is_ok());
        image::RgbImage::new(6, 6).save(&v.exports[1].path).unwrap();
        assert!(verified_reference(&v, &id).is_err());
        v.exports.pop();
        assert!(verified_reference(&v, &id).is_err());
    }

    #[test]
    fn draft_is_explicit_scoped_and_optimistic() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let db = Database::open(&root.join("test.db")).unwrap();
        let collection = format!(
            "capture-one-{}",
            hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()))
        );
        fs::create_dir(root.join("Output")).unwrap();
        let path = root.join("Output/reference.jpg");
        image::RgbImage::new(8, 8).save(&path).unwrap();
        let digest = hex::encode(Sha256::digest(fs::read(&path).unwrap()));
        let item = Export {
            path: path.clone(),
            digest,
            date: 1.0,
        };
        let id = reference_id(&root, &item);
        let versions = Versions {
            root,
            exports: vec![item],
            ..Default::default()
        };
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO projects(id,name,created_at) VALUES(?1,'Scope','now')",
                [&collection],
            )
            .unwrap();
            conn.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at)
                 VALUES('frame','hash',8,8,'raf',128,'now','now')",[]).unwrap();
            conn.execute("INSERT INTO collection_items(collection_id,image_id,position) VALUES(?1,'frame',0)",[&collection]).unwrap();
            conn.execute("INSERT INTO image_metadata(image_id,key,value,source) VALUES('frame','c1.versions',?1,?2)",
                params![serde_json::to_string(&versions).unwrap(),collection]).unwrap();
        }
        let plain = r#"{"adjust":{},"crop":[0,0,0,0]}"#;
        let matched =
            serde_json::json!({"adjust":{},"crop":[0,0,0,0],"captureReferenceId":id}).to_string();
        let save =
            |value: &str, old: Option<&str>| store_draft(&db, &collection, "frame", value, old);
        assert!(store_draft(&db, "other", "frame", plain, None).is_err());
        assert!(store_draft(&db, &collection, "other", plain, None).is_err());
        assert!(save("{}", None).is_err());
        assert!(save(&matched.replace(&id, "invalid"), None).is_err());
        save(plain, None).unwrap();
        assert!(save(&matched, None).is_err());
        assert!(save(&matched, Some("stale")).is_err());
        let backup = path.with_extension("bak");
        fs::rename(&path, &backup).unwrap();
        assert!(save(&matched, Some(plain)).is_err());
        fs::rename(&backup, &path).unwrap();
        save(&matched, Some(plain)).unwrap();
        fs::rename(&path, &backup).unwrap();
        let edited = matched.replace("[0,0,0,0]", "[5,0,0,0]");
        save(&edited, Some(&matched)).unwrap();
        let persisted: String = db
            .conn
            .lock()
            .query_row(
                "SELECT value FROM image_metadata WHERE key='c1.draft'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(persisted, edited);
    }

    #[test]
    fn failed_reference_is_not_a_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let f = root.join("Output/empty.jpg");
        fs::create_dir(root.join("Output")).unwrap();
        fs::write(&f, []).unwrap();
        assert!(jpeg(&f, &root).is_err());
        #[cfg(unix)]
        {
            let other = root.join("real.jpg");
            image::RgbImage::new(3, 3).save(&other).unwrap();
            let link = root.join("Output/link.jpg");
            std::os::unix::fs::symlink(&other, &link).unwrap();
            assert!(jpeg(&link, &root).is_err());
        }
    }
}
