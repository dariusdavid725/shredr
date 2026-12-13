use crate::{Diagnostics, link, rules};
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

pub fn node_output(root: &Path, rel: &str) -> bool {
    let matches_dir = |s: &str| s.trim_start_matches("./").trim_end_matches('/') == rel;
    if json(root, "tsconfig.json").is_some_and(|v| {
        v["compilerOptions"]["outDir"]
            .as_str()
            .is_some_and(matches_dir)
            && v["compilerOptions"]["noEmit"] != true
    }) {
        return true;
    }
    let Some(package) = json(root, "package.json") else {
        return false;
    };
    let Some(script) = package["scripts"]["build"].as_str() else {
        return false;
    };
    let args: Vec<_> = script.split_whitespace().collect();
    match args.as_slice() {
        ["vite", "build"] => {
            rel == "dist"
                && !entries(root)
                    .is_some_and(|names| names.iter().any(|name| name.starts_with("vite.config.")))
        }
        ["vite", "build", "--outDir", dir] | ["tsc", "--outDir", dir] => matches_dir(dir),
        _ => false,
    }
}

pub fn cargo_output(root: &Path, d: &mut Diagnostics) -> bool {
    let dir = root.join("target");
    let manifest = d.check(
        cargo(root).is_some_and(|c| c.workspace.is_some() || c.package.is_some()),
        "Cargo manifest recognized",
        "Cargo.toml missing a readable workspace or package",
    );
    let tag = d.check(
        read(&dir.join("CACHEDIR.TAG"))
            .is_some_and(|s| s.starts_with("Signature: 8a477f597d28d172789f06886806bc55")),
        "Cargo cache signature found",
        "CACHEDIR.TAG missing or invalid",
    );
    let fingerprint = d.check(
        json(&dir, ".rustc_info.json").is_some_and(|v| v["rustc_fingerprint"].is_number()),
        "Compiler fingerprint present",
        "Missing or invalid .rustc_info.json fingerprint",
    );
    let layout = d.check(
        entries(&dir).is_some_and(|names| {
            names
                .iter()
                .any(|n| matches!(n.as_str(), "debug" | "release"))
                && names.iter().all(|n| {
                    matches!(
                        n.as_str(),
                        "debug" | "release" | "tmp" | "CACHEDIR.TAG" | ".rustc_info.json"
                    )
                })
        }),
        "Cargo output layout recognized",
        "Expected debug or release and only known Cargo entries",
    );
    manifest && tag && fingerprint && layout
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
pub fn npm_matches(root: &Path, d: &mut Diagnostics) -> bool {
    d.unverified
        .push("Installed file contents have not been compared with package archives".into());
    let load = |path: &str, d: &mut Diagnostics| {
        let v = json(root, path);
        if v.is_none() {
            d.unverified
                .push(format!("{path} missing, unreadable or invalid JSON"))
        }
        v.unwrap_or_default()
    };
    let manifest = load("package.json", d);
    let lock = load("package-lock.json", d);
    let installed = load("node_modules/.package-lock.json", d);
    let declared = &lock["packages"][""];
    let groups = [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ];
    let mut valid = d.check(
        matches!(lock["lockfileVersion"].as_u64(), Some(2 | 3))
            && installed["lockfileVersion"] == 3,
        "Supported npm lockfile versions",
        "Expected root lock v2/v3 and installed lock v3",
    );
    valid &= d.check(
        manifest["name"].is_string() && manifest["name"] == declared["name"],
        "Project name matches root lock",
        "Missing or mismatched package name",
    );
    if manifest.get("workspaces").is_some() {
        valid = false;
        d.unverified
            .push("npm workspace resolution is unsupported".into())
    }
    for group in groups {
        if manifest[group] != declared[group] {
            valid = false;
            d.unverified
                .push(format!("Manifest and root lock disagree on {group}"))
        }
    }
    let empty = serde_json::Map::new();
    let packages = installed["packages"].as_object().unwrap_or(&empty);
    let direct = groups[..2]
        .iter()
        .filter_map(|k| manifest[k].as_object())
        .flat_map(|group| group.keys())
        .collect::<Vec<_>>();
    valid &= d.check(
        !direct.is_empty()
            && direct
                .iter()
                .all(|n| packages.contains_key(&format!("node_modules/{n}"))),
        "Direct dependencies listed in installed lock",
        "Missing dependency declarations or direct dependencies absent from installed lock",
    );
    let mut version_errors = 0;
    let mut integrity_errors = 0;
    for (key, p) in packages {
        let expected = &lock["packages"][key];
        let version = key.starts_with("node_modules/")
            && p["version"].is_string()
            && p["version"] == expected["version"];
        let integrity = p["integrity"]
            .as_str()
            .is_some_and(|i| i.starts_with("sha512-") && i.len() == 95)
            && p["integrity"] == expected["integrity"];
        if !version {
            version_errors += 1
        }
        if !integrity {
            integrity_errors += 1
        }
        if !version || !integrity {
            d.example(key.strip_prefix("node_modules/").unwrap_or(key).to_owned())
        }
    }
    if packages.is_empty() {
        valid = false;
        d.unverified
            .push("Installed lock has no package entries".into());
    } else {
        valid &= d.check(version_errors==0,"Installed lock versions match root lock",&format!("{version_errors} package paths have missing or mismatched versions or invalid paths"));
        valid &= d.check(
            integrity_errors == 0,
            "Installed lock integrity fields match root lock",
            &format!(
                "{integrity_errors} missing, unsupported or mismatched SHA-512 integrity fields"
            ),
        );
    }
    let dir = root.join("node_modules");
    let Some(names) = entries(&dir) else {
        d.unverified.push("Cannot enumerate node_modules".into());
        return false;
    };
    valid &= d.check(
        names.iter().any(|n| !n.starts_with('.')),
        "Package entries present",
        "No visible packages installed",
    );
    let before = d.issue_count;
    for name in names {
        if matches!(name.as_str(), ".bin" | ".package-lock.json") {
            continue;
        }
        let check = |path: String, d: &mut Diagnostics| {
            if !packages.contains_key(&format!("node_modules/{path}")) || !dir.join(&path).is_dir()
            {
                d.example(path)
            }
        };
        if name.starts_with('@') {
            match entries(&dir.join(&name)) {
                Some(children) if !children.is_empty() => {
                    for child in children {
                        check(format!("{name}/{child}"), d)
                    }
                }
                _ => d.example(name),
            }
        } else {
            check(name, d)
        }
    }
    valid &= d.check(
        before == d.issue_count,
        "Top-level packages and scope children match installed lock",
        "Unlisted entries, invalid package folders or unreadable scopes in node_modules",
    );
    valid
}
