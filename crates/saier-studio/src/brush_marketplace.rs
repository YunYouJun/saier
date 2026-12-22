use std::collections::HashMap;
use std::io::Write as _;
use std::process::{Command, Stdio};

use saier_brush::{
    compute_brush_package_digest_from_raw_json, extract_json_array_element_slices,
    extract_json_object_field_slices, normalize_support_links, parse_brush_package_json,
    sanitize_https_url, BrushDistributionMode, BrushSupportLink, MAX_FULL_PACK_LABEL_LEN,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BRUSH_MARKET_API_URL: &str = "https://api.yunle.fun/v1/storage/brush-market";
const EMBEDDED_CURATED_CATALOG_JSON: &str =
    include_str!("../../../site/public/brushes/catalog.json");
const MAX_MARKET_PAGES: usize = 10;
const MAX_MARKET_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceCatalogItem {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_zh: Option<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_zh: Option<String>,
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub author_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_url: Option<String>,
    pub license: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub likes: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub featured: bool,
    pub distribution: BrushDistributionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_pack_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_pack_label: Option<String>,
    #[serde(default)]
    pub support_links: Vec<BrushSupportLink>,
    #[serde(default)]
    pub preset_ids: Vec<String>,
    pub package_json: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceCatalogResponse {
    pub entries: Vec<MarketplaceCatalogItem>,
    pub offline: bool,
    pub needs_login: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn configure_silent_command(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn extract_raw_support_links(val: Option<&Value>) -> Vec<BrushSupportLink> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    for item in arr {
        if let Some(s) = item.as_str() {
            raw.push(BrushSupportLink {
                platform: saier_brush::BrushSupportPlatform::Website,
                url: s.to_owned(),
                label: None,
            });
        } else if let Some(obj) = item.as_object() {
            let Some(url) = obj.get("url").and_then(Value::as_str) else {
                continue;
            };
            let label = obj.get("label").and_then(Value::as_str).map(str::to_owned);
            raw.push(BrushSupportLink {
                platform: saier_brush::BrushSupportPlatform::Website,
                url: url.to_owned(),
                label,
            });
        }
    }
    raw
}

fn parse_entry_value(
    entry_val: &Value,
    raw_pkg_json: Option<&str>,
    verify_digest: bool,
) -> Option<MarketplaceCatalogItem> {
    let obj = entry_val.as_object()?;
    let slug = obj.get("slug")?.as_str()?.trim().to_owned();
    let name = obj.get("name")?.as_str()?.trim().to_owned();
    if slug.is_empty() || name.is_empty() {
        return None;
    }
    let pkg_val = obj.get("package")?;
    let package_json = match raw_pkg_json {
        Some(raw) => raw.to_owned(),
        None => serde_json::to_string(pkg_val).ok()?,
    };
    if verify_digest {
        let expected_digest = pkg_val
            .get("integrity")
            .and_then(|i| i.get("digest"))
            .and_then(Value::as_str)?;
        let computed = compute_brush_package_digest_from_raw_json(&package_json)?;
        if computed != expected_digest {
            return None;
        }
    }
    let decoded = parse_brush_package_json(&package_json).ok()?;

    let author_obj = obj.get("author").and_then(Value::as_object);
    let author_name = author_obj
        .and_then(|a| a.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| decoded.package.author.as_ref().map(|a| a.name.as_str()))
        .unwrap_or("Saier Artist")
        .to_owned();
    let author_handle = author_obj
        .and_then(|a| a.get("handle"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            decoded
                .package
                .author
                .as_ref()
                .and_then(|a| a.handle.clone())
        });
    let author_url = author_obj
        .and_then(|a| a.get("url"))
        .and_then(Value::as_str)
        .and_then(sanitize_https_url)
        .or_else(|| {
            decoded
                .package
                .author
                .as_ref()
                .and_then(|a| a.url.as_deref())
                .and_then(sanitize_https_url)
        });

    let full_pack_url = pkg_val
        .get("fullPackUrl")
        .and_then(Value::as_str)
        .and_then(sanitize_https_url)
        .or_else(|| {
            obj.get("fullPackUrl")
                .and_then(Value::as_str)
                .and_then(sanitize_https_url)
        });
    let full_pack_label = if full_pack_url.is_some() {
        pkg_val
            .get("fullPackLabel")
            .and_then(Value::as_str)
            .or_else(|| obj.get("fullPackLabel").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(MAX_FULL_PACK_LABEL_LEN).collect())
    } else {
        None
    };

    let is_sample = full_pack_url.is_some()
        || pkg_val.get("distribution").and_then(Value::as_str) == Some("sample")
        || obj.get("distribution").and_then(Value::as_str) == Some("sample");
    let distribution = if is_sample {
        BrushDistributionMode::Sample
    } else {
        BrushDistributionMode::Free
    };

    let mut combined_links = Vec::new();
    combined_links.extend(decoded.package.support_links.clone());
    combined_links.extend(extract_raw_support_links(obj.get("supportLinks")));
    if let Some(pkg_author) = &decoded.package.author {
        combined_links.extend(pkg_author.support_links.clone());
    }
    if let Some(a) = author_obj {
        combined_links.extend(extract_raw_support_links(a.get("supportLinks")));
    }
    let support_links = normalize_support_links(&combined_links);

    let preset_ids: Vec<String> = decoded.presets.iter().map(|p| p.id.clone()).collect();
    let tags: Vec<String> = obj
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    Some(MarketplaceCatalogItem {
        slug,
        name,
        name_zh: obj
            .get("nameZh")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        description: obj
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned(),
        description_zh: obj
            .get("descriptionZh")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        category: obj
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("community")
            .trim()
            .to_owned(),
        tags,
        author_name,
        author_handle,
        author_url,
        license: obj
            .get("license")
            .and_then(Value::as_str)
            .unwrap_or(&decoded.package.license)
            .trim()
            .to_owned(),
        downloads: obj.get("downloads").and_then(Value::as_u64).unwrap_or(0),
        likes: obj.get("likes").and_then(Value::as_u64).unwrap_or(0),
        updated_at: obj.get("updatedAt").and_then(Value::as_u64).unwrap_or(0),
        revision: obj.get("revision").and_then(Value::as_u64).unwrap_or(0),
        featured: obj
            .get("featured")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        distribution,
        full_pack_url,
        full_pack_label,
        support_links,
        preset_ids,
        package_json,
    })
}

fn extract_raw_entry_packages(raw_page_json: &str) -> Vec<Option<&str>> {
    let Some(fields) = extract_json_object_field_slices(raw_page_json) else {
        return Vec::new();
    };
    let Some((_, entries_raw)) = fields.iter().find(|(k, _)| k == "entries") else {
        return Vec::new();
    };
    let Some(elements) = extract_json_array_element_slices(entries_raw) else {
        return Vec::new();
    };
    elements
        .into_iter()
        .map(|el_raw| {
            extract_json_object_field_slices(el_raw)
                .and_then(|ef| ef.into_iter().find(|(k, _)| k == "package").map(|(_, v)| v))
        })
        .collect()
}

/// Parses the embedded open-source curated brush catalog synchronously with zero network access.
#[must_use]
pub fn curated_marketplace_catalog() -> MarketplaceCatalogResponse {
    let mut entries = Vec::new();
    let raw_pkgs = extract_raw_entry_packages(EMBEDDED_CURATED_CATALOG_JSON);
    if let Ok(root) = serde_json::from_str::<Value>(EMBEDDED_CURATED_CATALOG_JSON) {
        if let Some(arr) = root.get("entries").and_then(Value::as_array) {
            for (idx, item) in arr.iter().enumerate() {
                let raw_pkg = raw_pkgs.get(idx).copied().flatten();
                if let Some(parsed) = parse_entry_value(item, raw_pkg, false) {
                    entries.push(parsed);
                }
            }
        }
    }
    MarketplaceCatalogResponse {
        entries,
        offline: false,
        needs_login: false,
        error: None,
    }
}

fn post_market_json(body_json: &str, bearer_token: Option<&str>) -> Result<(u16, String), String> {
    let curl_bins: &[&str] = if cfg!(target_os = "windows") {
        &["curl.exe", "curl"]
    } else {
        &["/usr/bin/curl", "curl"]
    };
    let mut last_err = String::from("curl unavailable");
    for bin in curl_bins {
        let mut cmd = Command::new(bin);
        configure_silent_command(&mut cmd);
        cmd.args([
            "-sS",
            "--connect-timeout",
            "8",
            "--max-time",
            "15",
            "--max-redirs",
            "0",
            "--proto",
            "=https",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            "Accept: application/json",
        ]);
        if let Some(token) = bearer_token.map(str::trim).filter(|t| !t.is_empty()) {
            // Reject header injection characters before forwarding bearer tokens.
            if !token.bytes().any(|b| b <= 32 || b == 127) {
                cmd.args(["-H", &format!("Authorization: Bearer {token}")]);
            }
        }
        cmd.args([
            "-d",
            "@-",
            "-w",
            "\n%{http_code}",
            "--",
            BRUSH_MARKET_API_URL,
        ]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let Ok(mut child) = cmd.spawn() else {
            last_err = format!("{bin} spawn failed");
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(body_json.as_bytes());
        }
        match child.wait_with_output() {
            Ok(out) if out.status.success() => {
                if out.stdout.len() > MAX_MARKET_RESPONSE_BYTES {
                    return Err("marketplace response exceeded size limit".to_owned());
                }
                let text = String::from_utf8(out.stdout)
                    .map_err(|e| format!("response was not valid UTF-8: {e}"))?;
                let (body, code_str) = match text.rsplit_once('\n') {
                    Some((b, c)) => (b, c.trim()),
                    None => ("", text.trim()),
                };
                let status = code_str.parse::<u16>().unwrap_or(0);
                return Ok((status, body.to_owned()));
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                last_err = if stderr.is_empty() {
                    format!("{bin} exited with {}", out.status)
                } else {
                    stderr
                };
            }
            Err(e) => {
                last_err = format!("{bin} wait failed: {e}");
            }
        }
    }
    Err(last_err)
}

/// Fetches the live brush marketplace catalog from `api.yunle.fun` and merges it
/// with the embedded curated open-source catalog. Falls back cleanly to curated
/// entries when offline or unauthenticated.
#[must_use]
pub fn fetch_marketplace_catalog(
    bearer_token: Option<&str>,
    expected_uid: Option<&str>,
) -> MarketplaceCatalogResponse {
    let curated_base = curated_marketplace_catalog();
    let mut entries = curated_base.entries.clone();
    let uid = expected_uid
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    let auth_token = if uid.is_empty() { None } else { bearer_token };

    let mut cursor: Option<String> = None;
    let mut total_bytes = 0usize;
    let mut curated_counts: HashMap<String, (u64, u64)> = HashMap::new();
    let mut community_entries: Vec<MarketplaceCatalogItem> = Vec::new();

    for page_idx in 0..MAX_MARKET_PAGES {
        let mut req_map = serde_json::Map::new();
        req_map.insert("action".to_owned(), Value::String("list".to_owned()));
        req_map.insert(
            "cursor".to_owned(),
            cursor.clone().map_or(Value::Null, Value::String),
        );
        if !uid.is_empty() {
            req_map.insert("expectedUid".to_owned(), Value::String(uid.to_owned()));
        }
        let Ok(req_body) = serde_json::to_string(&Value::Object(req_map)) else {
            break;
        };
        let (status, resp_body) = match post_market_json(&req_body, auth_token) {
            Ok(res) => res,
            Err(err) => {
                return MarketplaceCatalogResponse {
                    entries,
                    offline: true,
                    needs_login: false,
                    error: Some(err),
                };
            }
        };
        if status == 401 {
            return MarketplaceCatalogResponse {
                entries,
                offline: true,
                needs_login: true,
                error: Some("HTTP 401".to_owned()),
            };
        }
        if !(200..300).contains(&status) {
            return MarketplaceCatalogResponse {
                entries,
                offline: true,
                needs_login: false,
                error: Some(format!("HTTP {status}")),
            };
        }
        total_bytes = total_bytes.saturating_add(resp_body.len());
        if total_bytes > MAX_MARKET_RESPONSE_BYTES {
            return MarketplaceCatalogResponse {
                entries,
                offline: true,
                needs_login: false,
                error: Some("catalog budget exceeded".to_owned()),
            };
        }
        let Ok(page) = serde_json::from_str::<Value>(&resp_body) else {
            return MarketplaceCatalogResponse {
                entries,
                offline: true,
                needs_login: false,
                error: Some("invalid marketplace JSON".to_owned()),
            };
        };
        if page_idx == 0 {
            if let Some(curated_obj) = page.get("curated").and_then(Value::as_object) {
                for (slug, stats) in curated_obj {
                    let dl = stats.get("downloads").and_then(Value::as_u64).unwrap_or(0);
                    let likes = stats.get("likes").and_then(Value::as_u64).unwrap_or(0);
                    curated_counts.insert(slug.clone(), (dl, likes));
                }
            }
        }
        if let Some(arr) = page.get("entries").and_then(Value::as_array) {
            let raw_pkgs = extract_raw_entry_packages(&resp_body);
            for (idx, raw) in arr.iter().enumerate() {
                if raw.get("hidden").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                let raw_pkg = raw_pkgs.get(idx).copied().flatten();
                if let Some(parsed) = parse_entry_value(raw, raw_pkg, true) {
                    community_entries.push(parsed);
                }
            }
        }
        let next = page
            .get("next")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if next.is_some() && next == cursor {
            break;
        }
        if next.is_none() {
            break;
        }
        cursor = next;
    }

    for entry in &mut entries {
        if let Some((dl, likes)) = curated_counts.get(&entry.slug) {
            entry.downloads = *dl;
            entry.likes = *likes;
        }
    }
    entries.extend(community_entries);

    MarketplaceCatalogResponse {
        entries,
        offline: false,
        needs_login: false,
        error: None,
    }
}

/// Best-effort installation counter update for signed-in accounts.
pub fn record_marketplace_install(slug: &str, bearer_token: &str, expected_uid: &str) {
    let uid = expected_uid.trim();
    let slug = slug.trim();
    if uid.is_empty() || slug.is_empty() || bearer_token.trim().is_empty() {
        return;
    }
    let body = serde_json::json!({
        "action": "install",
        "slug": slug,
        "expectedUid": uid,
    });
    if let Ok(json) = serde_json::to_string(&body) {
        let _ = post_market_json(&json, Some(bearer_token));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_catalog_loads_all_embedded_entries() {
        let catalog = curated_marketplace_catalog();
        assert!(!catalog.offline);
        assert_eq!(catalog.entries.len(), 10);
        for item in &catalog.entries {
            assert!(!item.slug.is_empty());
            assert!(!item.package_json.is_empty());
            assert!(!item.preset_ids.is_empty());
            assert!(parse_brush_package_json(&item.package_json).is_ok());
        }
    }
}
