//! Live, read-only discovery of bounded reusable-asset manifests.
//! Descriptive pack data never authorizes execution or paths outside a pack.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_MANIFEST: u64 = 8 * 1024 * 1024;
const MAX_SCAN_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SCAN_ENTRIES: usize = 65_536;

struct EntryBudget {
    limit: usize,
    consumed: usize,
    exhausted: bool,
}

impl EntryBudget {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            consumed: 0,
            exhausted: false,
        }
    }

    fn error(&self) -> String {
        format!(
            "Library exceeds {}-entry total enumeration limit",
            self.limit
        )
    }

    fn directory(&mut self, path: &Path) -> Result<Vec<std::fs::DirEntry>, String> {
        self.collect_entries(std::fs::read_dir(path).map_err(|e| e.to_string())?)
    }

    fn collect_entries(
        &mut self,
        source: impl Iterator<Item = std::io::Result<std::fs::DirEntry>>,
    ) -> Result<Vec<std::fs::DirEntry>, String> {
        if self.exhausted {
            return Err(self.error());
        }
        let mut entries = Vec::new();
        for entry in source {
            // One lookahead distinguishes exact exhaustion at EOF from an
            // oversized directory. Never store that over-budget entry, or a
            // filesystem-order-dependent prefix of an incomplete directory.
            if self.consumed == self.limit {
                self.exhausted = true;
                return Err(self.error());
            }
            self.consumed += 1;
            entries.push(entry.map_err(|e| e.to_string())?);
        }
        entries.sort_by_key(|entry| entry.file_name());
        Ok(entries)
    }
}

fn text<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{field} must be a nonempty string"))
}
fn identifier<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    let value = text(value, field)?;
    if !value
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        return Err(format!("Invalid {field}"));
    }
    Ok(value)
}
fn asset_path(base: &Path, value: &Value) -> Result<String, String> {
    let value = text(value, "file path")?;
    if value.contains(['\\', ':'])
        || Path::new(value).is_absolute()
        || value.split('/').any(|part| part == "..")
    {
        return Err(format!("Asset path must stay within its pack: {value}"));
    }
    let path = base
        .join(value)
        .canonicalize()
        .map_err(|_| format!("Missing or outside-pack asset: {value}"))?;
    if !path.starts_with(base) || !path.is_file() {
        return Err(format!("Missing or outside-pack asset: {value}"));
    }
    Ok(path.to_string_lossy().into_owned())
}
fn parse_pack(
    path: &Path,
    budget: &mut EntryBudget,
) -> Result<Option<(Value, Vec<Value>)>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_MANIFEST + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST {
        return Err("Manifest exceeds 8 MiB".into());
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let data: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !data.is_object() {
        return Err("Manifest must be an object".into());
    }
    let legacy = match data["schema"].as_str() {
        Some("texture-workshop-asset-library") => false,
        Some("texture-workshop-alpha-library") => true,
        _ => return Ok(None),
    };
    if data["version"].as_u64() != Some(1) {
        return Err("Unsupported asset library version".into());
    }
    let id = identifier(&data["id"], "pack ID")?;
    let name = text(&data["name"], "pack name")?;
    let source = data[if legacy { "brushes" } else { "assets" }]
        .as_array()
        .ok_or("Manifest must contain an asset list")?;
    let base = path.parent().ok_or("Pack has no directory")?;
    let mut assets = Vec::new();
    let mut seen = HashSet::new();
    let mut all_tags = BTreeSet::new();
    let mut kinds = BTreeMap::<String, usize>::new();
    for raw in source {
        if !raw.is_object() {
            return Err("Asset entry must be an object".into());
        }
        let local = identifier(&raw["id"], "asset ID")?;
        if !seen.insert(local) {
            return Err(format!("Duplicate asset ID: {local}"));
        }
        let mut tags = BTreeSet::new();
        if let Some(raw_tags) = raw.get("tags") {
            for tag in raw_tags.as_array().ok_or("Tags must be a string array")? {
                tags.insert(
                    tag.as_str()
                        .ok_or("Tags must be a string array")?
                        .to_owned(),
                );
            }
        }
        for key in ["family", "collection"] {
            if let Some(tag) = raw[key].as_str() {
                tags.insert(tag.to_owned());
            }
        }
        let kind = if legacy {
            "brush"
        } else {
            identifier(&raw["kind"], "asset kind")?
        };
        let mut asset = json!({"id":format!("{id}/{local}"),"asset_id":local,
            "name":text(&raw["name"],"asset name")?,"kind":kind,"pack_id":id,"pack_name":name,
            "manifest":path.to_string_lossy(),"tags":tags,
            "file":asset_path(base,&raw[if legacy{"alpha"}else{"file"}])?});
        for key in ["preview", "master"] {
            if raw.get(key).is_some_and(|v| !v.is_null()) {
                asset[key] = json!(asset_path(base, &raw[key])?);
            }
        }
        asset["metadata"] = if legacy {
            let mut metadata = serde_json::Map::new();
            for key in [
                "family",
                "collection",
                "original_name",
                "source_size",
                "working_size",
                "suggested_brush",
                "circular_footprint_coverage_loss",
                "alpha_sha256",
            ] {
                if let Some(value) = raw.get(key) {
                    metadata.insert(key.into(), value.clone());
                }
            }
            Value::Object(metadata)
        } else {
            let metadata = raw.get("metadata").cloned().unwrap_or_else(|| json!({}));
            if !metadata.is_object() {
                return Err(format!("Invalid metadata for {local}"));
            }
            metadata
        };
        all_tags.extend(tags);
        *kinds.entry(kind.into()).or_default() += 1;
        assets.push(asset);
    }
    let mut pack = json!({"id":id,"name":name,"manifest":path.to_string_lossy(),"asset_count":assets.len(),"kinds":kinds,"tags":all_tags});
    for (key, default) in [("readme", "README.md"), ("catalog", "catalog.html")] {
        if data.get(key).is_some_and(|v| !v.is_null()) {
            pack[key] = json!(asset_path(base, &data[key])?);
        } else if base.join(default).is_file() {
            pack[key] = json!(asset_path(base, &json!(default))?);
        }
    }
    let projects = budget
        .directory(base)?
        .into_iter()
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "twproj"))
        .collect::<Vec<_>>();
    pack["projects"] = json!(
        projects
            .iter()
            .map(|p| asset_path(base, &json!(p.file_name().unwrap().to_string_lossy())))
            .collect::<Result<Vec<_>, _>>()?
    );
    Ok(Some((pack, assets)))
}

fn scan(
    root: &Path,
    directory: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    manifests: &mut Vec<PathBuf>,
    errors: &mut Vec<Value>,
    budget: &mut EntryBudget,
) {
    if budget.exhausted {
        return;
    }
    if depth > 64 {
        errors.push(json!({"path":directory,"error":"Library exceeds 64-directory nesting limit"}));
        return;
    }
    let resolved = match directory.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            errors.push(json!({"path":directory,"error":error.to_string()}));
            return;
        }
    };
    if !resolved.starts_with(root) {
        errors.push(json!({"path":directory,"error":"Directory resolves outside library root"}));
        return;
    }
    if !visited.insert(resolved.clone()) {
        return;
    }
    if visited.len() > 8192 {
        errors.push(json!({"path":root,"error":"Library exceeds 8192-directory scan limit"}));
        return;
    }
    let entries = match budget.directory(&resolved) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(json!({"path":resolved,"error":error}));
            return;
        }
    };
    for entry in entries {
        if budget.exhausted || visited.len() > 8192 || manifests.len() > 4096 {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            scan(root, &path, depth + 1, visited, manifests, errors, budget);
        } else if entry.file_name() == "manifest.json" {
            match path.canonicalize() {
                Ok(path) if path.starts_with(root) => manifests.push(path),
                _ => errors
                    .push(json!({"path":path,"error":"Manifest resolves outside library root"})),
            }
        }
    }
}
fn words(value: &str) -> BTreeSet<String> {
    value
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}
fn score(asset: &Value, terms: &BTreeSet<String>) -> usize {
    let fields = [
        (words(asset["name"].as_str().unwrap()), 5),
        (
            words(
                &asset["tags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            3,
        ),
        (words(asset["pack_name"].as_str().unwrap()), 2),
        (
            words(&format!(
                "{} {}",
                asset["asset_id"].as_str().unwrap(),
                asset["metadata"]
            )),
            1,
        ),
    ];
    terms
        .iter()
        .map(|term| {
            fields
                .iter()
                .filter_map(|(tokens, weight)| tokens.contains(term).then_some(*weight))
                .max()
                .unwrap_or(0)
        })
        .sum()
}

/// Query explicit roots. The session adapter validates user-selected roots against its workspace.
pub fn query(roots: &[PathBuf], mode: &str, params: &Value) -> Result<Value, String> {
    query_with_entry_limit(roots, mode, params, MAX_SCAN_ENTRIES)
}

fn query_with_entry_limit(
    roots: &[PathBuf],
    mode: &str,
    params: &Value,
    entry_limit: usize,
) -> Result<Value, String> {
    if roots.is_empty() || roots.len() > 8 {
        return Err("Choose 1–8 library roots".into());
    }
    let limit = params
        .get("limit")
        .map(|v| {
            v.as_u64()
                .filter(|v| (1..=1000).contains(v))
                .ok_or("Library limit must be 1–1000")
        })
        .transpose()?
        .unwrap_or(20) as usize;
    let offset = params
        .get("offset")
        .map(|v| v.as_u64().ok_or("Library offset must be nonnegative"))
        .transpose()?
        .unwrap_or(0);
    let offset = usize::try_from(offset).map_err(|_| "Library offset is too large")?;
    let optional = |key| params.get(key).map(|v| text(v, key)).transpose();
    let kind = optional("kind")?;
    let filter_pack = optional("pack")?;
    let terms = words(optional("query")?.unwrap_or(""));
    let mut manifests = Vec::new();
    let mut errors = Vec::new();
    let mut visited = HashSet::new();
    let mut budget = EntryBudget::new(entry_limit);
    for root in roots {
        match root.canonicalize() {
            Ok(root) if root.is_dir() => scan(
                &root,
                &root,
                0,
                &mut visited,
                &mut manifests,
                &mut errors,
                &mut budget,
            ),
            _ => errors.push(json!({"path":root,"error":"Library root does not exist"})),
        };
    }
    manifests.sort();
    manifests.dedup();
    if manifests.len() > 4096 {
        errors.push(json!({"error":"Library exceeds 4096-manifest scan limit"}));
        manifests.truncate(4096);
    }
    let mut packs = Vec::new();
    let mut scan_bytes = 0;
    for path in manifests {
        if budget.exhausted {
            break;
        }
        let result = (|| {
            let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
            scan_bytes += size;
            if size > MAX_MANIFEST {
                return Err("Manifest exceeds 8 MiB".into());
            }
            if scan_bytes > MAX_SCAN_BYTES {
                return Err("Library manifests exceed 64 MiB scan budget".into());
            }
            parse_pack(&path, &mut budget)
        })();
        match result {
            Ok(Some(pack)) => packs.push(pack),
            Ok(None) => {}
            Err(error) => errors.push(json!({"path":path,"error":error})),
        }
        if scan_bytes > MAX_SCAN_BYTES {
            break;
        }
    }
    let mut counts = BTreeMap::<String, usize>::new();
    for (pack, _) in &packs {
        *counts
            .entry(pack["id"].as_str().unwrap().into())
            .or_default() += 1;
    }
    for (id, count) in &counts {
        if *count > 1 {
            errors
                .push(json!({"pack_id":id,"error":"Duplicate pack ID; ambiguous packs excluded"}));
        }
    }
    packs.retain(|(pack, _)| counts[pack["id"].as_str().unwrap()] == 1);
    packs.sort_by(|a, b| a.0["id"].as_str().cmp(&b.0["id"].as_str()));
    let mut found = Vec::new();
    let mut pack_summaries = Vec::new();
    for (mut pack, assets) in packs {
        if filter_pack.is_some_and(|id| pack["id"] != id) {
            continue;
        }
        let assets = assets
            .into_iter()
            .filter(|a| kind.is_none_or(|kind| a["kind"] == kind))
            .collect::<Vec<_>>();
        pack["matching_asset_count"] = json!(assets.len());
        if !assets.is_empty() || kind.is_none() {
            pack_summaries.push(pack);
        }
        found.extend(assets);
    }
    let mut result = json!({"complete":errors.is_empty(),"roots":roots,"asset_count":found.len(),"errors":errors});
    match mode {
        "list" => result["packs"] = json!(pack_summaries),
        "search" => {
            let mut ranked = found
                .into_iter()
                .map(|asset| (score(&asset, &terms), asset))
                .filter(|(score, _)| *score > 0 || terms.is_empty())
                .collect::<Vec<_>>();
            ranked.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then(a.1["id"].as_str().cmp(&b.1["id"].as_str()))
            });
            result["total"] = json!(ranked.len());
            result["offset"] = json!(offset);
            result["limit"] = json!(limit);
            result["assets"] = json!(
                ranked
                    .into_iter()
                    .skip(offset)
                    .take(limit)
                    .map(|(score, mut asset)| {
                        asset["relevance"] = json!(score);
                        asset
                    })
                    .collect::<Vec<_>>()
            );
        }
        "get" => {
            let id = text(&params["id"], "qualified asset ID")?;
            result["asset"] = found
                .into_iter()
                .find(|asset| asset["id"] == id)
                .ok_or("Library asset not found; inspect inventory completeness and errors")?;
        }
        _ => return Err("Unknown library query".into()),
    }
    if serde_json::to_vec(&result)
        .map_err(|e| e.to_string())?
        .len()
        > 3_500_000
    {
        return Err("Library response exceeds transport budget; narrow the query".into());
    }
    Ok(result)
}

/// The default library is bundled application data; overrides stay in the active workspace.
pub fn session_query(workspace: &Path, mode: &str, params: &Value) -> Result<Value, String> {
    let root = if let Some(root) = params.get("root") {
        crate::bridge::resolve_path(workspace, text(root, "library root")?, true)?
    } else {
        let adjacent = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.join("assets")));
        if let Some(root) = adjacent.filter(|p| p.is_dir()) {
            root
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
        }
    };
    let mut roots = vec![root];
    let managed = workspace.join(".texture-workshop/brush-presets");
    if params.get("root").is_none() && managed.is_dir() {
        roots.push(managed);
    }
    query(&roots, mode, params)
}

/// Resolve a catalogued image without broadening the ordinary workspace file API.
pub fn selected_image(workspace: &Path, params: &Value) -> Result<crate::asset::Resource, String> {
    use sha2::{Digest, Sha256};
    let selected = session_query(workspace, "get", params)?;
    let asset = &selected["asset"];
    if asset["kind"] == "brush_preset" {
        return Err("Use paint.preset.apply for a brush preset".into());
    }
    let path = PathBuf::from(text(&asset["file"], "asset file")?);
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .map_err(|e| e.to_string())?
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 128 * 1024 * 1024 {
        return Err("Library image exceeds 128 MiB resource limit".into());
    }
    crate::pixels::Pixels::decode(&bytes)?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    if asset["metadata"]["alpha_sha256"]
        .as_str()
        .is_some_and(|expected| expected != hash)
    {
        return Err("Library image checksum differs from its manifest; refresh the pack".into());
    }
    Ok(crate::asset::Resource {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        sha256: hash,
        provenance: Some(format!("library:{}", text(&asset["id"], "asset ID")?)),
        bytes: std::sync::Arc::new(bytes),
    })
}

#[cfg(test)]
mod scan_budget_tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let mut random = [0; 8];
            getrandom::fill(&mut random).unwrap();
            let root = std::env::temp_dir().join(format!(
                "tw-library-budget-{:x}",
                u64::from_le_bytes(random)
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn query(&self, limit: usize) -> Value {
            query_with_entry_limit(std::slice::from_ref(&self.0), "list", &json!({}), limit)
                .unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn wide_flat_directory_reports_entry_budget_without_a_manifest() {
        let fixture = Fixture::new();
        for index in 0..96 {
            std::fs::write(fixture.0.join(format!("loose-{index}.txt")), b"").unwrap();
        }
        let observed = std::cell::Cell::new(0);
        let entries = std::fs::read_dir(&fixture.0)
            .unwrap()
            .inspect(|_| observed.set(observed.get() + 1));
        assert!(EntryBudget::new(32).collect_entries(entries).is_err());
        assert_eq!(
            observed.get(),
            33,
            "stop after the one over-budget lookahead"
        );
        let result = fixture.query(32);
        assert_eq!(result["complete"], false);
        assert_eq!(result["asset_count"], 0);
        assert!(
            result["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|error| { error["error"].as_str().unwrap().contains("32-entry") })
        );
    }

    #[test]
    fn sample_projects_share_the_total_enumeration_budget_and_sort_when_complete() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("image.png"), b"metadata only").unwrap();
        for project in ["z.twproj", "m.twproj", "a.twproj"] {
            std::fs::write(fixture.0.join(project), b"metadata only").unwrap();
        }
        std::fs::write(
            fixture.0.join("manifest.json"),
            json!({
                "schema":"texture-workshop-asset-library", "version":1,
                "id":"budget", "name":"Budget", "assets":[{
                    "id":"one", "name":"One", "kind":"texture", "file":"image.png"
                }]
            })
            .to_string(),
        )
        .unwrap();
        // Five entries are visited by discovery. Project enumeration must use
        // that same remaining allowance, rather than start a separate budget.
        let limited = fixture.query(9);
        assert_eq!(limited["complete"], false);
        assert_eq!(limited["asset_count"], 0);
        assert!(
            limited["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|error| { error["error"].as_str().unwrap().contains("9-entry") })
        );
        let complete = fixture.query(10);
        assert_eq!(complete["complete"], true);
        assert_eq!(complete["asset_count"], 1);
        let projects = complete["packs"][0]["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|path| {
                Path::new(path.as_str().unwrap())
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(projects, ["a.twproj", "m.twproj", "z.twproj"]);
        assert_eq!(complete, fixture.query(10));
    }
}
