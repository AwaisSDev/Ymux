//! The agent skill that teaches agents to use ymux.

use std::path::Path;

use anyhow::Result;

pub const SKILL_MD: &str = include_str!("../skill/ymux/SKILL.md");

/// Writes (or removes) `<skills_dir>/ymux/SKILL.md`.
pub fn install(skills_dir: &Path, remove: bool, dry_run: bool) -> Result<String> {
  let dir = skills_dir.join("ymux");
  let file = dir.join("SKILL.md");
  if remove {
    if dry_run {
      return Ok(format!("would remove {}", dir.display()));
    }
    if file.exists() {
      std::fs::remove_file(&file)?;
      let _ = std::fs::remove_dir(&dir);
      return Ok(format!("removed {}", file.display()));
    }
    return Ok(format!("{} not installed", file.display()));
  }
  if std::fs::read_to_string(&file).is_ok_and(|s| s == SKILL_MD) {
    return Ok(format!("{}: already up to date", file.display()));
  }
  if dry_run {
    return Ok(format!("would write {}", file.display()));
  }
  std::fs::create_dir_all(&dir)?;
  std::fs::write(&file, SKILL_MD)?;
  Ok(format!("installed skill {}", file.display()))
}
