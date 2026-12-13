use serde::Deserialize;
use std::{collections::HashSet, io};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    version: u8,
    pub sources: Vec<String>,
    pub ecosystems: Vec<Ecosystem>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ecosystem {
    pub id: String,
    pub markers: Vec<String>,
    #[serde(default)]
    pub activity_outputs: Vec<String>,
    pub artifacts: Vec<String>,
    pub restore: String,
    #[serde(default)]
    all: bool,
}
pub fn matches(pattern: &str, name: &str) -> bool {
    if let Some((a, b)) = pattern.split_once('*') {
        name.len() > a.len() + b.len() && name.starts_with(a) && name.ends_with(b)
    } else {
        pattern == name
    }
}
impl Ecosystem {
    pub fn detected(&self, names: &HashSet<String>) -> bool {
        let found = |m: &String| names.iter().any(|n| matches(m, n));
        if self.all {
            self.markers.iter().all(found)
        } else {
            self.markers.iter().any(found)
        }
    }
}
pub fn load() -> io::Result<Rules> {
    let rules: Rules =
        toml::from_str(include_str!("../../../rules/rules.toml")).map_err(io::Error::other)?;
    let mut ids = HashSet::new();
    if rules.version != 1
        || rules.ecosystems.iter().any(|e| {
            !ids.insert(&e.id)
                || e.markers.is_empty()
                || e.artifacts
                    .iter()
                    .chain(&e.activity_outputs)
                    .chain(&e.markers)
                    .any(|p| {
                        p.contains(['\\', ':'])
                            || p.matches('*').count() > 1
                            || p.split('/').any(|s| matches!(s, "" | "." | ".." | "*"))
                    })
        })
    {
        return Err(io::Error::other("Invalid built-in ecosystem rules"));
    }
    Ok(rules)
}
