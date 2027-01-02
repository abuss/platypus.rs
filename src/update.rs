//! Self-update / update check (issue #107), ported from the Go port's
//! internal/update. Zero HTTP dependencies: plain `curl -fsSL` subprocesses,
//! exactly like the external-formatter plumbing. The release workflow
//! publishes bare binaries (platypus-linux-x86_64, platypus-macos-aarch64,
//! platypus-macos-x86_64) plus a SHA256SUMS file of bare basenames, so there is
//! no archive extraction step — download, verify sha256, replace.

use sha2::Digest as _;

pub(crate) const LATEST_URL: &str =
    "https://api.github.com/repos/abuss/platypus.rs/releases/latest";

/// Release asset name for the current platform, or None where we publish
/// nothing (Windows, risc-v, ...). Matches .github/workflows/release.yml.
pub fn asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("platypus-linux-x86_64"),
        ("macos", "x86_64") => Some("platypus-macos-x86_64"),
        ("macos", "aarch64") => Some("platypus-macos-aarch64"),
        _ => None,
    }
}

/// "v0.3.2"/"0.3.2" -> [0,3,2]; anything else -> None (Go parseVersion port).
pub fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut out = [0u64; 3];
    let fields: Vec<&str> = v.trim().trim_start_matches('v').split('.').collect();
    if fields.len() != 3 {
        return None;
    }
    for (i, f) in fields.iter().enumerate() {
        out[i] = f.parse().ok()?;
    }
    Some(out)
}

/// Is `latest` newer than `current`? Unparseable on either side → false
/// (never nag a version we cannot order).
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (Some(have), Some(want)) = (parse_version(current), parse_version(latest)) else {
        return false;
    };
    for i in 0..3 {
        if have[i] != want[i] {
            return want[i] > have[i];
        }
    }
    false
}

/// The release bits we act on.
#[derive(Debug, PartialEq)]
pub struct Latest {
    pub version: String, // tag_name, e.g. "v0.3.2"
    pub asset_url: Option<String>,
    pub sums_url: Option<String>,
}

/// Parse the GitHub releases/latest JSON (only the fields we use).
pub fn parse_latest(json: &[u8]) -> Result<Latest, String> {
    #[derive(serde::Deserialize)]
    struct Release {
        #[serde(default)]
        tag_name: String,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    #[derive(serde::Deserialize)]
    struct Asset {
        #[serde(default)]
        name: String,
        #[serde(default)]
        browser_download_url: String,
    }
    let rel: Release =
        serde_json::from_slice(json).map_err(|e| format!("bad release JSON: {e}"))?;
    let name = asset_name();
    let mut latest = Latest {
        version: rel.tag_name,
        asset_url: None,
        sums_url: None,
    };
    for a in rel.assets {
        if name == Some(a.name.as_str()) {
            latest.asset_url = Some(a.browser_download_url.clone());
        } else if a.name == "SHA256SUMS" {
            latest.sums_url = Some(a.browser_download_url.clone());
        }
    }
    Ok(latest)
}

/// SHA256SUMS line "hash  basename": find the hash for `name` (Go
/// checksumOf port; the checksums file never lists itself).
pub fn checksum_of(sums: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(sums);
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if let (Some(hash), Some(file)) = (fields.next(), fields.next())
            && file == name
            && fields.next().is_none()
        {
            return Some(hash.to_string());
        }
    }
    None
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("curl")
        .args(["-fsSL", url])
        .output()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url}: curl exit {}", out.status));
    }
    Ok(out.stdout)
}

pub fn latest_release() -> Result<Latest, String> {
    parse_latest(&fetch(LATEST_URL)?)
}

/// Download the platform asset, verify it against SHA256SUMS, then replace
/// the running executable: back it up as <name>.bak, stage the new binary
/// beside it, chmod, rename into place.
pub fn install(latest: &Latest) -> Result<(), String> {
    let name = asset_name().ok_or("platypus publishes no build for this platform")?;
    let asset_url = latest
        .asset_url
        .as_deref()
        .ok_or(format!("release {} has no {name}", latest.version))?;
    let sums_url = latest
        .sums_url
        .as_deref()
        .ok_or(format!("release {} has no SHA256SUMS", latest.version))?;
    let sums = fetch(sums_url)?;
    let want = checksum_of(&sums, name).ok_or(format!("{name} is not listed in SHA256SUMS"))?;
    let bytes = fetch(asset_url)?;
    let digest = sha2::Sha256::digest(&bytes);
    let got: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        return Err(format!("{name} does not match its checksum"));
    }

    let exe = std::env::current_exe().map_err(|e| format!("cannot find own executable: {e}"))?;
    let target = exe.canonicalize().unwrap_or_else(|_| exe.clone());
    let dir = target
        .parent()
        .ok_or(format!("{} has no parent dir", target.display()))?
        .to_path_buf();
    let bak = dir.join(format!(
        "{}.bak",
        target
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    let staged = dir.join(format!(".platypus-update-{}", std::process::id()));
    std::fs::rename(&target, &bak).map_err(|e| format!("backup to {}: {e}", bak.display()))?;
    std::fs::write(&staged, &bytes).map_err(|e| {
        let _ = std::fs::rename(&bak, &target); // undo the backup move
        format!("could not stage update: {e}")
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    if let Err(e) = std::fs::rename(&staged, &target) {
        let _ = std::fs::remove_file(&staged);
        let _ = std::fs::rename(&bak, &target);
        return Err(format!("could not move update into place: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_table() {
        assert_eq!(parse_version("v0.3.2"), Some([0, 3, 2]));
        assert_eq!(parse_version("0.3.2"), Some([0, 3, 2]));
        assert_eq!(parse_version("0.3"), None); // missing patch
        assert_eq!(parse_version("0.3.2.1"), None); // too many
        assert_eq!(parse_version("v1.2.3-rc1"), None); // not plain numeric
        assert_eq!(parse_version("latest"), None);
    }

    #[test]
    fn is_newer_table() {
        assert!(is_newer("v0.3.2", "v0.4.0"));
        assert!(is_newer("v0.3.2", "v0.3.10")); // numeric, not lexicographic
        assert!(is_newer("v0.9.0", "v0.10.0"));
        assert!(!is_newer("v0.3.2", "v0.3.2"));
        assert!(!is_newer("v0.4.0", "v0.3.2"));
        assert!(!is_newer("v1.0.0", "v1.0.0"));
        assert!(!is_newer("garbage", "v1.0.0")); // can't order → never nag
        assert!(!is_newer("v1.0.0", "garbage"));
    }

    #[test]
    fn checksum_of_matches_basename_only() {
        let sums = b"aaa  platypus-linux-x86_64\nbbb  platypus-macos-aarch64\nccc  platypus-macos-x86_64\n";
        assert_eq!(
            checksum_of(sums, "platypus-linux-x86_64").as_deref(),
            Some("aaa")
        );
        assert_eq!(
            checksum_of(sums, "platypus-macos-x86_64").as_deref(),
            Some("ccc")
        );
        assert_eq!(checksum_of(sums, "platypus-windows"), None);
        assert_eq!(checksum_of(sums, "SHA256SUMS"), None, "never lists itself");
        assert_eq!(checksum_of(b"malformed line\n", "x"), None);
    }

    #[test]
    fn parse_latest_picks_asset_and_sums() {
        let json = br#"{"tag_name":"v9.9.9","assets":[
            {"name":"platypus-linux-x86_64","browser_download_url":"https://x/platypus-linux-x86_64"},
            {"name":"platypus-macos-aarch64","browser_download_url":"https://x/m"},
            {"name":"SHA256SUMS","browser_download_url":"https://x/sums"}]}"#;
        let rel = parse_latest(json).unwrap();
        assert_eq!(rel.version, "v9.9.9");
        let me = asset_name().expect("CI platforms have an asset name");
        assert!(rel.sums_url.as_deref() == Some("https://x/sums"));
        if me == "platypus-linux-x86_64" {
            assert_eq!(
                rel.asset_url.as_deref(),
                Some("https://x/platypus-linux-x86_64")
            );
        }
    }

    #[test]
    fn parse_latest_survives_missing_assets() {
        let json = br#"{"tag_name":"v1.0.0","assets":[]}"#;
        let rel = parse_latest(json).unwrap();
        assert_eq!(rel.asset_url, None);
        assert_eq!(rel.sums_url, None);
    }

    #[test]
    fn parse_latest_rejects_garbage() {
        assert!(parse_latest(b"not json").is_err());
    }

    #[test]
    fn install_reports_missing_asset_without_touching_network() {
        let rel = Latest {
            version: "v9.9.9".into(),
            asset_url: None,
            sums_url: Some("https://x/sums".into()),
        };
        let err = install(&rel).unwrap_err();
        assert!(err.contains("has no"), "{err}");
    }
}
