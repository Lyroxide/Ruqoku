//! Shaping with harfrust and a bounded cache.
//!
//! Results are kept in font units, so one entry serves every size. The key
//! holds the face, the direction (and so the feature set) and the text, so a
//! writing-mode switch can never reuse glyphs shaped for the other direction.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use harfrust::{Buffer, Direction, Feature, Language, ShapeOptions, ShaperFont, Tag};

use crate::fonts::{Face, FaceId};

/// One shaped glyph in font units. `cluster` is a byte offset into the run text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SGlyph {
    pub glyph: u32,
    pub cluster: u32,
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    /// Left to right (horizontal mode, sideways runs, horizontal-in-vertical).
    Ltr,
    /// Top to bottom with vertical alternates (upright runs in vertical mode).
    Ttb,
}

const DEFAULT_MAX_BYTES_PER_GEN: usize = 16 * 1024 * 1024;

type Bucket = HashMap<Box<str>, Arc<[SGlyph]>>;

pub struct ShapeCache {
    young: HashMap<(FaceId, Dir), Bucket>,
    old: HashMap<(FaceId, Dir), Bucket>,
    young_entries: usize,
    old_entries: usize,
    young_bytes: usize,
    cap: usize,
    max_bytes: usize,
    pub hits: u64,
    pub misses: u64,
}

impl Default for ShapeCache {
    fn default() -> Self {
        Self::with_capacity(16_384)
    }
}

fn entry_bytes(text_len: usize, glyphs_len: usize) -> usize {
    text_len + glyphs_len * std::mem::size_of::<SGlyph>() + 64
}

impl ShapeCache {
    pub fn with_capacity(cap: usize) -> Self {
        ShapeCache {
            young: HashMap::new(),
            old: HashMap::new(),
            young_entries: 0,
            old_entries: 0,
            young_bytes: 0,
            cap,
            max_bytes: DEFAULT_MAX_BYTES_PER_GEN,
            hits: 0,
            misses: 0,
        }
    }

    fn get(&mut self, face: FaceId, dir: Dir, text: &str) -> Option<Arc<[SGlyph]>> {
        let bucket = (face, dir);
        let young = self.young.get(&bucket).and_then(|m| m.get(text)).cloned();
        let found = young.or_else(|| {
            let (key, v) = self.old.get_mut(&bucket)?.remove_entry(text)?;
            self.old_entries -= 1;
            self.insert(face, dir, key, v.clone());
            Some(v)
        });
        *if found.is_some() { &mut self.hits } else { &mut self.misses } += 1;
        found
    }

    /// What is known of a run, without counting it as used: an old one that
    /// moved up could fill the young ones and drop the rest of the old.
    fn peek(&self, face: FaceId, dir: Dir, text: &str) -> Option<Arc<[SGlyph]>> {
        let bucket = (face, dir);
        [&self.young, &self.old].into_iter().find_map(|g| g.get(&bucket)?.get(text)).cloned()
    }

    fn insert(&mut self, face: FaceId, dir: Dir, text: Box<str>, v: Arc<[SGlyph]>) {
        let bytes = entry_bytes(text.len(), v.len());
        if self.young_entries >= self.cap || self.young_bytes + bytes > self.max_bytes {
            self.old = std::mem::take(&mut self.young);
            self.old_entries = self.young_entries;
            self.young_entries = 0;
            self.young_bytes = 0;
        }
        // Another thread may have shaped it in the meantime.
        if self.young.entry((face, dir)).or_default().insert(text, v).is_none() {
            self.young_entries += 1;
            self.young_bytes += bytes;
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.young_entries + self.old_entries
    }
}

/// Shapes runs through a cache shared with other threads, which is free while
/// a new run is shaped: a frame never waits for text measured elsewhere.
pub struct Shaper<'a> {
    cache: &'a Mutex<ShapeCache>,
    keep: bool,
    buf: Buffer,
}

impl<'a> Shaper<'a> {
    pub fn new(cache: &'a Mutex<ShapeCache>) -> Self {
        Shaper { cache, keep: true, buf: Buffer::new() }
    }

    /// One that leaves the cache as it is: what is only measured would push
    /// out what is on screen.
    pub fn passing(cache: &'a Mutex<ShapeCache>) -> Self {
        Shaper { keep: false, ..Shaper::new(cache) }
    }

    pub fn shape(&mut self, face: &Face, dir: Dir, text: &str) -> Arc<[SGlyph]> {
        let known = {
            let mut cache = self.cache.lock().unwrap();
            if self.keep { cache.get(face.id, dir, text) } else { cache.peek(face.id, dir, text) }
        };
        known.unwrap_or_else(|| {
            let shaped: Arc<[SGlyph]> = shape_with_buf(face, dir, text, &mut self.buf).into();
            if self.keep {
                self.cache.lock().unwrap().insert(face.id, dir, text.into(), shaped.clone());
            }
            shaped
        })
    }
}

fn japanese() -> Option<Language> {
    Language::new("ja")
}

/// Shapes `text` with `face` in font units.
pub fn shape(face: &Face, dir: Dir, text: &str) -> Vec<SGlyph> {
    let mut buf = Buffer::new();
    shape_with_buf(face, dir, text, &mut buf)
}

fn shape_with_buf(face: &Face, dir: Dir, text: &str, buf: &mut Buffer) -> Vec<SGlyph> {
    if text.is_empty() {
        return Vec::new();
    }
    let sf = ShaperFont::new(&face.font);
    buf.clear();
    buf.push_str(text);
    buf.guess_segment_properties();
    buf.set_language(japanese());
    let features: &[Feature] = match dir {
        Dir::Ltr => {
            buf.set_direction(Direction::LeftToRight);
            &[]
        }
        Dir::Ttb => {
            buf.set_direction(Direction::TopToBottom);
            const F: [Feature; 2] = [
                Feature { tag: Tag::new(b"vert"), value: 1, start: 0, end: u32::MAX },
                Feature { tag: Tag::new(b"vrt2"), value: 1, start: 0, end: u32::MAX },
            ];
            &F
        }
    };
    if harfrust::shape(&sf, buf, ShapeOptions::new().features(features)).is_err() {
        return Vec::new();
    }
    let infos = buf.glyph_infos();
    let pos = buf.glyph_positions();
    let mut out: Vec<SGlyph> = infos
        .iter()
        .zip(pos)
        .map(|(i, p)| SGlyph {
            glyph: i.glyph_id,
            cluster: i.cluster,
            x_advance: p.x_advance as f32,
            y_advance: p.y_advance as f32,
            x_offset: p.x_offset as f32,
            y_offset: p.y_offset as f32,
        })
        .collect();
    if dir == Dir::Ttb && !face.has_vmtx {
        synthesize_vertical_metrics(face, &mut out);
    }
    out
}

fn synthesize_vertical_metrics(face: &Face, glyphs: &mut [SGlyph]) {
    let asc = face.ascender * face.upem;
    for g in glyphs {
        let w = face.h_advance(g.glyph);
        g.y_advance = -face.upem;
        g.x_offset = -w / 2.0;
        g.y_offset = -asc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::FontRegistry;
    use ruqoku_core::font::FamilyId;

    #[test]
    fn vertical_alternates_are_applied() {
        let r = FontRegistry::bundled().unwrap();
        let f = r.face(r.load(&FamilyId::Bundled("noto-serif-jp".into()), 400).unwrap());
        for c in ['、', '。', '「', 'ー', '…'] {
            let nominal = f.glyph_for(c).unwrap();
            let v = shape(&f, Dir::Ttb, &c.to_string());
            assert_eq!(v.len(), 1);
            assert_ne!(v[0].glyph, nominal, "{c} has no vertical alternate");
            assert!((v[0].y_advance + f.upem).abs() < 1.0, "{c}: one em down");
        }
        let h = shape(&f, Dir::Ltr, "「");
        assert_eq!(h[0].glyph, f.glyph_for('「').unwrap());
    }

    #[test]
    fn cache_reuses() {
        let r = FontRegistry::bundled().unwrap();
        let f = r.face(r.load(&FamilyId::Bundled("noto-sans-jp".into()), 400).unwrap());
        let cache = Mutex::new(ShapeCache::with_capacity(2));
        let mut c = Shaper::new(&cache);
        let a = c.shape(&f, Dir::Ltr, "abc");
        let b = c.shape(&f, Dir::Ltr, "abc");
        assert!(Arc::ptr_eq(&a, &b));
        c.shape(&f, Dir::Ttb, "abc");
        c.shape(&f, Dir::Ltr, "x");
        c.shape(&f, Dir::Ltr, "y");
        let c = cache.lock().unwrap();
        assert!(c.len() <= 4);
        assert_eq!((c.hits, c.misses), (1, 4));
    }

    #[test]
    fn measuring_a_known_run_pushes_out_no_other() {
        let r = FontRegistry::bundled().unwrap();
        let f = r.face(r.load(&FamilyId::Bundled("noto-sans-jp".into()), 400).unwrap());
        let cache = Mutex::new(ShapeCache::with_capacity(2));
        let shown: Vec<_> = ["a", "b", "c", "d"].map(|s| Shaper::new(&cache).shape(&f, Dir::Ltr, s)).into();
        let measured = Shaper::passing(&cache).shape(&f, Dir::Ltr, "a");
        assert!(Arc::ptr_eq(&measured, &shown[0]), "measuring uses what is known");
        Shaper::passing(&cache).shape(&f, Dir::Ltr, "e");
        let again = Shaper::new(&cache).shape(&f, Dir::Ltr, "b");
        assert!(Arc::ptr_eq(&again, &shown[1]));
        let c = cache.lock().unwrap();
        assert_eq!((c.hits, c.misses), (1, 4));
    }
}
