//! Loadouts as folders: `ftll loadout export <name> <dir>` and `ftll loadout apply-dir <dir>`, so
//! a loadout can live in a git repository. The commander stays the source of truth: apply-dir
//! sends the folder's loadout to it.
//!
//! ```text
//! <dir>/loadout.yaml            the loadout; each skill names its folder (`dir: skills/<name>`)
//! <dir>/skills/<name>/SKILL.md  …and the skill's other files
//! ```
//!
//! Secrets never leave the commander: items keep their `secret:NAME` references.

use std::path::{Path, PathBuf};

use ftll_protocol::config::{Item, Loadout, Skill, SkillFile};
use serde_json::Value;

use super::Failure;

pub const FILE: &str = "loadout.yaml";

/// The loadout's YAML for a folder, with each skill's files in `skills/<name>/`, and the files
/// to write there (relative path, blob).
pub fn to_folder(loadout: &Loadout) -> Result<(String, Vec<(String, SkillFile)>), Failure> {
    let mut value = serde_json::to_value(loadout).map_err(|error| Failure::failed(error.to_string()))?;
    let mut files = Vec::new();
    if let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) {
        for (item, typed) in items.iter_mut().zip(&loadout.items) {
            if let Item::Skill(skill) = typed {
                let dir = format!("skills/{}", skill.name);
                for file in &skill.files {
                    files.push((format!("{dir}/{}", file.path), file.clone()));
                }
                if let Some(object) = item.as_object_mut() {
                    object.remove("files");
                    object.insert("dir".into(), dir.into());
                }
            }
        }
    }
    let yaml = serde_norway::to_string(&value).map_err(|error| Failure::failed(error.to_string()))?;
    Ok((yaml, files))
}

/// A skill folder's files, read from disk, to store on the commander.
pub struct Upload {
    pub path: String,
    pub source: PathBuf,
    pub executable: bool,
}

/// Each skill's files to upload, by the skill's index among the items.
pub type Uploads = Vec<(usize, Vec<Upload>)>;

/// Reads `<dir>/loadout.yaml`: the loadout, with each skill's `dir` turned into the files to
/// upload, keyed by the skill's index among the items.
pub fn from_folder(dir: &Path) -> Result<(Value, Uploads), Failure> {
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Failure::failed(format!("could not read {}: {error}", path.display())))?;
    let mut value: Value = serde_norway::from_str(&text)
        .map_err(|error| Failure::failed(format!("{}: {error}", path.display())))?;
    let mut uploads = Vec::new();
    if let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) {
        for (index, item) in items.iter_mut().enumerate() {
            let is_skill = item.get("kind").and_then(Value::as_str) == Some("skill");
            let Some(folder) = item.get("dir").and_then(Value::as_str).map(str::to_owned) else {
                continue;
            };
            if !is_skill {
                continue;
            }
            let root = dir.join(&folder);
            let root = root
                .canonicalize()
                .map_err(|error| Failure::failed(format!("{}: {error}", root.display())))?;
            let base = dir
                .canonicalize()
                .map_err(|error| Failure::failed(error.to_string()))?;
            if !root.starts_with(&base) {
                return Err(Failure::failed(format!("{folder} is outside {}", dir.display())));
            }
            let files = super::import::skill_folder(&root).map_err(Failure::failed)?;
            uploads.push((
                index,
                files
                    .into_iter()
                    .map(|file| Upload {
                        path: file.path,
                        source: file.source,
                        executable: file.executable,
                    })
                    .collect(),
            ));
            if let Some(object) = item.as_object_mut() {
                object.remove("dir");
                object.insert("files".into(), Value::Array(Vec::new()));
            }
        }
    }
    Ok((value, uploads))
}

/// Puts uploaded files into the skill items of `value` and reads the loadout.
pub fn finish(mut value: Value, stored: Vec<(usize, Vec<SkillFile>)>) -> Result<Loadout, Failure> {
    if let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) {
        for (index, files) in stored {
            if let Some(item) = items.get_mut(index) {
                item["files"] =
                    serde_json::to_value(files).map_err(|error| Failure::failed(error.to_string()))?;
            }
        }
    }
    let loadout: Loadout =
        serde_json::from_value(value).map_err(|error| Failure::failed(format!("{FILE}: {error}")))?;
    loadout.validate().map_err(Failure::failed)?;
    Ok(loadout)
}

/// A skill built from uploaded files.
pub fn skill(name: String, description: Option<String>, files: Vec<SkillFile>) -> Item {
    Item::Skill(Skill {
        name,
        description,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::config::Rule;
    use ftll_protocol::lane::BlobId;

    #[test]
    fn a_loadout_goes_to_a_folder_and_back() {
        let blob = BlobId::parse(&"b".repeat(64)).unwrap();
        let loadout = Loadout {
            description: "Shared tools".into(),
            extends: vec!["base".into()],
            items: vec![
                Item::Rule(Rule {
                    name: "style".into(),
                    text: "Be brief.\n".into(),
                }),
                skill(
                    "pdf".into(),
                    Some("Read PDFs.".into()),
                    vec![SkillFile {
                        path: "SKILL.md".into(),
                        blob: blob.clone(),
                        size: 5,
                        executable: false,
                    }],
                ),
            ],
            ..Loadout::new("team")
        };
        let (yaml, files) = to_folder(&loadout).unwrap();
        assert!(yaml.contains("dir: skills/pdf"), "{yaml}");
        assert!(!yaml.contains(blob.as_str()));
        assert_eq!(files[0].0, "skills/pdf/SKILL.md");

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), &yaml).unwrap();
        std::fs::create_dir_all(dir.path().join("skills/pdf")).unwrap();
        std::fs::write(dir.path().join("skills/pdf/SKILL.md"), "hello").unwrap();
        let (value, uploads) = from_folder(dir.path()).unwrap();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].0, 1);
        assert_eq!(uploads[0].1[0].path, "SKILL.md");
        let stored = vec![(
            1,
            vec![SkillFile {
                path: "SKILL.md".into(),
                blob,
                size: 5,
                executable: false,
            }],
        )];
        assert_eq!(finish(value, stored).unwrap(), loadout);
    }

    #[test]
    fn a_skill_folder_outside_the_loadout_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("SKILL.md"), "x").unwrap();
        let yaml = format!(
            "name: team\nitems:\n- kind: skill\n  name: x\n  dir: {}\n",
            outside.path().display()
        );
        std::fs::write(dir.path().join(FILE), yaml).unwrap();
        assert!(from_folder(dir.path()).is_err());
    }
}
