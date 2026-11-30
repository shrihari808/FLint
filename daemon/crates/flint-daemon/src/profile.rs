//! The saved display name (`<data_dir>/profile.json`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Profile {
    pub display_name: String,
}

fn profile_path(data_dir: &Path) -> PathBuf {
    data_dir.join("profile.json")
}

/// The saved profile, if one with a non-empty name exists.
pub fn load_profile(data_dir: &Path) -> Option<Profile> {
    let raw = std::fs::read(profile_path(data_dir)).ok()?;
    serde_json::from_slice::<Profile>(&raw)
        .ok()
        .filter(|p| !p.display_name.trim().is_empty())
}

/// Save a display name. Returns the trimmed name.
pub fn save_profile(data_dir: &Path, name: &str) -> anyhow::Result<String> {
    let name = name.trim().to_string();
    anyhow::ensure!(!name.is_empty(), "display name cannot be empty");
    std::fs::create_dir_all(data_dir)?;
    let profile = Profile {
        display_name: name.clone(),
    };
    std::fs::write(profile_path(data_dir), serde_json::to_vec_pretty(&profile)?)?;
    Ok(name)
}

/// `--author` flag > saved profile > OS user name > "Producer".
pub fn resolve_author(data_dir: &Path, flag: Option<String>) -> String {
    if let Some(name) = flag.filter(|n| !n.trim().is_empty()) {
        return name.trim().to_string();
    }
    if let Some(p) = load_profile(data_dir) {
        return p.display_name;
    }
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Producer".to_string())
}
