//! Read and write Feeding Frenzy's `FFArchive.saf`.
//!
//! Layout (little-endian):
//!
//! ```text
//! header   "FFAS" | u32 version (1) | u32 offset of the table of contents
//! data     every file's bytes, back to back, starting at offset 12
//! toc      u32 version | 16-byte toc hash | u32 count | count entries
//! entry    u32 offset | u32 size | 16-byte file hash | u16 name length (with NUL) | name | NUL
//! ```
//!
//! Both hashes are MD5 with a non-standard starting state derived from the seed
//! 0x53414646 ("FFAS"), see ArchiveLoader in FeedingFrenzy.exe (0x45d130, 0x45e2e0).
//! The file hash covers the file's bytes; the toc hash covers everything in the toc
//! after the hash itself. The game refuses to start when either one is wrong.

use std::path::Path;

pub const MAGIC: &[u8; 4] = b"FFAS";
pub const SEED: u32 = 0x5341_4646;

fn iv(seed: u32) -> [u32; 4] {
    [
        seed.wrapping_mul(0x0B).wrapping_add(0x6745_2301),
        seed.wrapping_mul(0x47).wrapping_sub(0x1032_5477),
        seed.wrapping_mul(0x25).wrapping_sub(0x6745_2302),
        seed.wrapping_mul(0x61).wrapping_add(0x1032_5476),
    ]
}

const R: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
    21,
];

fn k_table() -> [u32; 64] {
    let mut k = [0u32; 64];
    for (i, v) in k.iter_mut().enumerate() {
        *v = ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u64 as u32;
    }
    k
}

/// MD5 of `data`, started from the game's seeded state instead of the standard one.
pub fn ff_hash(data: &[u8]) -> [u8; 16] {
    let k = k_table();
    let mut h = iv(SEED);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_le_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let m: Vec<u32> = chunk.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i {
                0..16 => ((b & c) | (!b & d), i),
                16..32 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..48 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(R[i]));
        }
        h = [h[0].wrapping_add(a), h[1].wrapping_add(b), h[2].wrapping_add(c), h[3].wrapping_add(d)];
    }
    let mut out = [0u8; 16];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// A file name as stored (Latin-1) to a String, and back.
pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

pub fn to_latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

/// How names are compared: lower case, forward slashes.
pub fn norm(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct Archive {
    pub entries: Vec<Entry>,
    pub version: u32,
}

fn u32_at(b: &[u8], p: usize) -> Result<u32, String> {
    b.get(p..p + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "archive is cut short".to_string())
}

impl Archive {
    pub fn load(path: &Path) -> Result<Archive, String> {
        let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Archive::parse(&raw).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(raw: &[u8]) -> Result<Archive, String> {
        if raw.len() < 12 || &raw[..4] != MAGIC {
            return Err("not a Feeding Frenzy archive".into());
        }
        let toc = u32_at(raw, 8)? as usize;
        let version = u32_at(raw, toc)?;
        let stored = raw.get(toc + 4..toc + 20).ok_or("archive is cut short")?;
        if ff_hash(&raw[toc + 20..]) != stored {
            return Err("table of contents hash does not match".into());
        }
        let count = u32_at(raw, toc + 20)?;
        let mut pos = toc + 24;
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let off = u32_at(raw, pos)? as usize;
            let size = u32_at(raw, pos + 4)? as usize;
            let len =
                raw.get(pos + 24..pos + 26).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or("archive is cut short")?
                    as usize;
            let name = latin1(raw.get(pos + 26..pos + 25 + len).ok_or("archive is cut short")?);
            pos += 26 + len;
            let data = raw.get(off..off + size).ok_or("archive is cut short")?.to_vec();
            entries.push(Entry { name, data });
        }
        Ok(Archive { entries, version })
    }

    fn find(&self, name: &str) -> Option<usize> {
        let key = norm(name);
        self.entries.iter().position(|e| e.name.to_lowercase() == key)
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub fn get(&self, name: &str) -> Result<&[u8], String> {
        self.find(name).map(|i| self.entries[i].data.as_slice()).ok_or_else(|| format!("{name} is not in the archive"))
    }

    pub fn text(&self, name: &str) -> Result<String, String> {
        self.get(name).map(latin1)
    }

    /// Replace a file, or add it at the end when the archive has no such name.
    pub fn put(&mut self, name: &str, data: Vec<u8>) {
        match self.find(name) {
            Some(i) => self.entries[i].data = data,
            None => self.entries.push(Entry { name: norm(name), data }),
        }
    }

    pub fn put_text(&mut self, name: &str, text: &str) {
        self.put(name, to_latin1(text));
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut toc = (self.entries.len() as u32).to_le_bytes().to_vec();
        for e in &self.entries {
            toc.extend_from_slice(&(out.len() as u32).to_le_bytes());
            toc.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
            toc.extend_from_slice(&ff_hash(&e.data));
            let mut name = to_latin1(&e.name);
            name.push(0);
            toc.extend_from_slice(&(name.len() as u16).to_le_bytes());
            toc.extend_from_slice(&name);
            out.extend_from_slice(&e.data);
        }
        let toc_at = out.len() as u32;
        out[8..12].copy_from_slice(&toc_at.to_le_bytes());
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&ff_hash(&toc));
        out.extend_from_slice(&toc);
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, self.to_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_every_file() {
        let a = Archive {
            entries: vec![
                Entry { name: "config/a.xml".into(), data: b"<a/>".to_vec() },
                Entry { name: "resources/b.png".into(), data: vec![1, 2, 3, 250] },
            ],
            version: 1,
        };
        let b = Archive::parse(&a.to_bytes()).unwrap();
        assert_eq!(b.entries.len(), 2);
        assert_eq!(b.get("CONFIG\\A.xml").unwrap(), b"<a/>");
        assert_eq!(b.get("resources/b.png").unwrap(), &[1, 2, 3, 250]);
    }

    #[test]
    fn a_changed_toc_is_refused() {
        let a = Archive { entries: vec![Entry { name: "x".into(), data: vec![9] }], version: 1 };
        let mut raw = a.to_bytes();
        let last = raw.len() - 2;
        raw[last] ^= 1;
        assert!(Archive::parse(&raw).is_err());
    }
}
