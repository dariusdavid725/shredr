use crate::{link, rules};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, io::Read, path::Path};

// Treat unreadable, oversized and linked metadata as missing evidence.
fn read(path: &Path) -> Option<String> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let m = fs::symlink_metadata(path).ok()?;
    if link(&m) || !m.is_file() || m.len() > LIMIT {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= LIMIT as usize).then_some(text)
}
#[derive(Deserialize)]
struct Cargo {
    workspace: Option<Workspace>,
    package: Option<toml::Table>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Workspace {
    members: Vec<String>,
    exclude: Vec<String>,
}
impl Workspace {
    pub fn includes(&self, path: &str) -> bool {
        let matches = |pattern: &String| {
            let mut parts = path.split('/');
            pattern
                .trim_end_matches('/')
                .trim_start_matches("./")
                .split('/')
                .all(|segment| {
                    parts
                        .next()
                        .is_some_and(|part| rules::matches(segment, part))
                })
                && parts.next().is_none()
        };
        self.members.iter().any(matches) && !self.exclude.iter().any(matches)
    }
}
fn cargo(root: &Path) -> Option<Cargo> {
    toml::from_str(&read(&root.join("Cargo.toml"))?).ok()
}
pub fn workspace(root: &Path) -> Option<Workspace> {
    cargo(root)?.workspace
}
// Cargo puts build script outputs under target/<profile>/build/<crate>/<hash>/out.
pub fn generated_rust(path: &Path) -> bool {
    if path.extension().is_none_or(|e| e != "rs")
        || !path.parent().is_some_and(|p| p.ends_with("out"))
    {
        return false;
    }
    let Some(hash) = path.ancestors().nth(2) else {
        return false;
    };
    hash.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && hash.ancestors().nth(2).is_some_and(|p| {
            p.ends_with("target/debug/build") || p.ends_with("target/release/build")
        })
}

pub fn cargo_output(root: &Path) -> bool {
    let dir = root.join("target");
    cargo(root).is_some_and(|c| c.workspace.is_some() || c.package.is_some())
        && read(&dir.join("CACHEDIR.TAG"))
            .is_some_and(|s| s.starts_with("Signature: 8a477f597d28d172789f06886806bc55"))
        && read(&dir.join(".rustc_info.json"))
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .is_some_and(|v| v["rustc_fingerprint"].is_number())
        && entries(&dir).is_some_and(|names| {
            names
                .iter()
                .any(|n| matches!(n.as_str(), "debug" | "release"))
                && names.iter().all(|n| {
                    matches!(
                        n.as_str(),
                        "debug" | "release" | "tmp" | "CACHEDIR.TAG" | ".rustc_info.json"
                    )
                })
        })
}
fn entries(dir: &Path) -> Option<Vec<String>> {
    fs::read_dir(dir)
        .ok()?
        .map(|e| e.ok()?.file_name().into_string().ok())
        .collect()
}
fn json(root: &Path, name: &str) -> Option<Value> {
    serde_json::from_str(&read(&root.join(name))?).ok()
}
pub fn build_script(root: &Path) -> bool {
    json(root, "package.json").is_some_and(|v| {
        v["scripts"]["build"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    })
}
pub fn npm_matches(root: &Path) -> bool {
    let Some(manifest) = json(root, "package.json") else {
        return false;
    };
    let Some(lock) = json(root, "package-lock.json") else {
        return false;
    };
    let Some(installed) = json(root, "node_modules/.package-lock.json") else {
        return false;
    };
    let declared = &lock["packages"][""];
    let Some(packages) = installed["packages"].as_object() else {
        return false;
    };
    let groups = [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ];
    if !matches!(lock["lockfileVersion"].as_u64(), Some(2 | 3))
        || installed["lockfileVersion"] != 3
        || manifest["name"].as_str().is_none()
        || manifest["name"] != declared["name"]
        || manifest.get("workspaces").is_some()
        || packages.is_empty()
        || groups[..2]
            .iter()
            .filter_map(|k| manifest[k].as_object())
            .flat_map(|group| group.keys())
            .any(|name| !packages.contains_key(&format!("node_modules/{name}")))
        || groups.iter().any(|k| manifest[k] != declared[k])
        || !groups[..2]
            .iter()
            .any(|k| manifest[k].as_object().is_some_and(|o| !o.is_empty()))
    {
        return false;
    }
    let Some(names) = entries(&root.join("node_modules")) else {
        return false;
    };
    names.iter().any(|n| !n.starts_with('.'))
        && names.iter().all(|n| {
            matches!(n.as_str(), ".bin" | ".package-lock.json")
                || packages.contains_key(&format!("node_modules/{n}"))
                || (n.starts_with('@')
                    && packages
                        .keys()
                        .any(|k| k.starts_with(&format!("node_modules/{n}/"))))
        })
        && packages.iter().all(|(key, p)| {
            let expected = &lock["packages"][key];
            key.starts_with("node_modules/")
                && p["version"].is_string()
                && p["version"] == expected["version"]
                && p["integrity"]
                    .as_str()
                    .is_some_and(|i| i.starts_with("sha512-") && i.len() == 95)
                && p["integrity"] == expected["integrity"]
        })
}
