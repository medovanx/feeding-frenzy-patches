//! Read-only access to FFArchive.saf: the fish art and fonts the overlay draws.

use crate::log;
use std::collections::BTreeMap;
use std::sync::OnceLock;

struct Index {
    data: Vec<u8>,
    toc: BTreeMap<String, (usize, usize)>,
    /// Stage friendly name ("Stage 1: Small Fish, Small Pond") -> player animPath ("resources/angelfish/").
    species: BTreeMap<String, String>,
}

static INDEX: OnceLock<Index> = OnceLock::new();

fn u32_at(b: &[u8], p: usize) -> Option<usize> {
    b.get(p..p + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// The value of attribute `name` in the first tag starting with `tag_start` (or anywhere,
/// when `tag_start` is empty).
fn attr(xml: &str, tag_start: &str, name: &str) -> String {
    let t = if tag_start.is_empty() { Some(0) } else { xml.find(tag_start) };
    let Some(t) = t else { return String::new() };
    let end = xml[t..].find('>').map(|e| t + e);
    let key = format!("{name}=\"");
    let Some(a) = xml[t..].find(&key).map(|a| t + a) else { return String::new() };
    if !tag_start.is_empty() && end.is_some_and(|e| a > e) {
        return String::new();
    }
    let a = a + key.len();
    xml[a..].find('"').map(|b| xml[a..a + b].to_string()).unwrap_or_default()
}

pub fn open(path: &std::path::Path) -> bool {
    let Ok(data) = std::fs::read(path) else { return false };
    if data.len() < 12 || &data[..4] != saf::MAGIC {
        return false;
    }
    let mut toc = BTreeMap::new();
    let mut parse = || -> Option<()> {
        let at = u32_at(&data, 8)?;
        let count = u32_at(&data, at + 20)?;
        let mut p = at + 24;
        for _ in 0..count {
            let (off, size) = (u32_at(&data, p)?, u32_at(&data, p + 4)?);
            let len = u16::from_le_bytes([*data.get(p + 24)?, *data.get(p + 25)?]) as usize;
            let name = saf::latin1(data.get(p + 26..p + 26 + len.saturating_sub(1))?);
            toc.insert(saf::norm(&name), (off, size));
            p += 26 + len;
        }
        Some(())
    };
    parse();
    log!("archive: {} files", toc.len());
    let mut index = Index { data, toc, species: BTreeMap::new() };
    build_species(&mut index);
    let _ = INDEX.set(index);
    true
}

fn read_in(ix: &Index, name: &str) -> Option<Vec<u8>> {
    let &(off, size) = ix.toc.get(&saf::norm(name))?;
    ix.data.get(off..off + size).map(|s| s.to_vec())
}

fn build_species(ix: &mut Index) {
    let stages: Vec<String> =
        ix.toc.keys().filter(|n| n.starts_with("config/stages/") && n.ends_with("/stage.xml")).cloned().collect();
    for name in stages {
        let Some(xml) = read_in(ix, &name).map(|b| saf::latin1(&b)) else { continue };
        let friendly = attr(&xml, "<stage", "friendlyName");
        let cfg = attr(&xml, "<playerFish", "config");
        if friendly.is_empty() || cfg.is_empty() {
            continue;
        }
        let Some(fish) = read_in(ix, &cfg).map(|b| saf::latin1(&b)) else { continue };
        let mut anim = saf::norm(&attr(&fish, "<playerFish", "animPath"));
        if anim.is_empty() {
            continue;
        }
        if !anim.ends_with('/') {
            anim.push('/');
        }
        ix.species.insert(friendly, anim);
    }
    log!("archive: {} stages mapped to player fish", ix.species.len());
}

/// A file's bytes; name like "config/fish/angelplayer.xml".
pub fn read(name: &str) -> Option<Vec<u8>> {
    read_in(INDEX.get()?, name)
}

/// Every file whose name starts with `prefix`, in name order.
pub fn list(prefix: &str) -> Vec<String> {
    let Some(ix) = INDEX.get() else { return Vec::new() };
    let p = saf::norm(prefix);
    ix.toc.range(p.clone()..).take_while(|(k, _)| k.starts_with(&p)).map(|(k, _)| k.clone()).collect()
}

pub fn species_for_stage(friendly: &str) -> String {
    INDEX.get().and_then(|ix| ix.species.get(friendly).cloned()).unwrap_or_else(|| "resources/angelfish/".into())
}
