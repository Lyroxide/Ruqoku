//! A PDF is a second painter for the proof pages. Keep the positions and
//! vertical alternates that were shaped there; never reflow text in the PDF.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;

use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::types::{CidFontType, Direction, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};
use ruqoku_core::images;
use subsetter::GlyphRemapper;

use crate::proof::{Glyph, Proof};
use crate::{Face, FaceId};

/// Only fonts that supplied ink to this proof need permission, including
/// fallback glyphs in readings, page numbers and running headings.
pub fn restricted_font(proof: &Proof) -> Option<String> {
    let mut checked = BTreeSet::new();
    for glyph in proof.pages.iter().flat_map(|page| &page.glyphs) {
        if !checked.insert(glyph.face) {
            continue;
        }
        let face = proof.fonts.face(glyph.face);
        let os2 = FontRef::new(&face.data).and_then(|font| font.os2());
        // Restricted embedding, no subsetting, or bitmap-only embedding.
        if os2.is_ok_and(|table| table.fs_type() & 0x0302 != 0) {
            return Some(
                proof.fonts.family(&face.family).map_or_else(|| face.family.to_string(), |family| family.name),
            );
        }
    }
    None
}

pub fn encode(proof: &Proof) -> io::Result<Vec<u8>> {
    if proof.pages.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no pages to print"));
    }
    if let Some(font) = restricted_font(proof) {
        return Err(io::Error::other(format!("{font} does not permit subset embedding")));
    }
    let mut pdf = Pdf::new();
    let mut next = Ref::new(1);
    let tree = next.bump();
    pdf.catalog(next.bump()).pages(tree).lang(TextStr("ja")).viewer_preferences().direction(Direction::R2L);
    pdf.document_info(next.bump())
        .title(TextStr(&proof.title))
        .author(TextStr(&proof.author))
        .producer(TextStr("Ruqoku"));
    let mut fonts = BTreeMap::<FaceId, Subset>::new();
    let mut pictures = HashMap::new();
    let mut kids = Vec::new();
    let height = proof.height;
    for page in &proof.pages {
        let mut content = Content::new();
        let picture = if let Some(pic) = &page.picture {
            let hash = blake3::hash(&pic.png);
            let id = match pictures.get(&hash) {
                Some(&id) => id,
                None => {
                    let id = next.bump();
                    embed_picture(&mut pdf, id, &pic.png)?;
                    pictures.insert(hash, id);
                    id
                }
            };
            content
                .save_state()
                .transform([pic.width, 0.0, 0.0, pic.height, pic.x, height - pic.y - pic.height])
                .x_object(Name(b"Im"))
                .restore_state();
            Some(id)
        } else {
            None
        };
        if !page.rules.is_empty() {
            content.set_stroke_gray(0.78);
            for rule in &page.rules {
                content
                    .set_line_width(rule.weight)
                    .move_to(rule.x1, height - rule.y1)
                    .line_to(rule.x2, height - rule.y2)
                    .stroke();
            }
        }
        if !page.glyphs.is_empty() {
            content.begin_text();
            let mut active = None;
            for glyph in &page.glyphs {
                let font = fonts.entry(glyph.face).or_insert_with(|| Subset::new(next.bump(), glyph.face));
                let key = (glyph.face, glyph.size);
                if active != Some(key) {
                    content.set_font(font.name(), glyph.size);
                    active = Some(key);
                }
                font.show(&mut content, glyph, height)?;
            }
            content.end_text();
        }

        let stream = next.bump();
        pdf.stream(stream, &compress_to_vec_zlib(&content.finish(), 6)).filter(Filter::FlateDecode);
        let page_id = next.bump();
        kids.push(page_id);
        let mut out = pdf.page(page_id);
        out.parent(tree).contents(stream);
        let mut resources = out.resources();
        if let Some(id) = picture {
            resources.x_objects().pair(Name(b"Im"), id);
        }
        if !page.glyphs.is_empty() {
            let mut refs = resources.fonts();
            for font in fonts.values() {
                refs.pair(font.name(), font.id);
            }
        }
    }
    pdf.pages(tree).media_box(Rect::new(0.0, 0.0, proof.width, height)).count(kids.len() as i32).kids(kids);
    for (id, font) in fonts {
        font.embed(&proof.fonts.face(id), &mut pdf, &mut next)?;
    }
    Ok(pdf.finish())
}

fn embed_picture(pdf: &mut Pdf, id: Ref, png: &[u8]) -> io::Result<()> {
    let pic = images::decode(png, images::MAX_PIXELS).map_err(io::Error::other)?;
    // The paper is white. Flatten transparency before printing, without
    // reducing the resolution of the illustration or introducing JPEG loss.
    let mut rgb = Vec::with_capacity(pic.rgba.len() / 4 * 3);
    for pixel in pic.rgba.chunks_exact(4) {
        let alpha = u16::from(pixel[3]);
        for &channel in &pixel[..3] {
            rgb.push(255 - ((u16::from(255 - channel) * alpha + 127) / 255) as u8);
        }
    }
    let compressed = compress_to_vec_zlib(&rgb, 6);
    let mut image = pdf.image_xobject(id, &compressed);
    image.filter(Filter::FlateDecode);
    image.width(pic.width as i32).height(pic.height as i32).bits_per_component(8);
    image.color_space().device_rgb();
    Ok(())
}

struct Subset {
    id: Ref,
    resource: String,
    glyphs: GlyphRemapper,
    text: BTreeMap<u16, String>,
}

impl Subset {
    fn new(id: Ref, face: FaceId) -> Self {
        Self { id, resource: format!("F{}", face.0), glyphs: GlyphRemapper::new(), text: BTreeMap::new() }
    }

    fn name(&self) -> Name<'_> {
        Name(self.resource.as_bytes())
    }

    fn show(&mut self, content: &mut Content, glyph: &Glyph, height: f32) -> io::Result<()> {
        let gid = u16::try_from(glyph.id).map_err(io::Error::other)?;
        let cid = self.glyphs.remap(gid);
        // More than one spelling can shape to the same glyph. Preserve the
        // source of such occurrences without duplicating the font subset.
        let alternate =
            glyph.text.as_ref().filter(|s| s.is_empty() || self.text.entry(cid).or_insert_with(|| s.to_string()) != *s);
        if let Some(text) = alternate {
            content.begin_marked_content_with_properties(Name(b"Span")).properties().actual_text(TextStr(text));
        }
        let (x, y) = (glyph.x, height - glyph.y);
        content.set_text_matrix(if glyph.sideways { [0.0, -1.0, 1.0, 0.0, x, y] } else { [1.0, 0.0, 0.0, 1.0, x, y] });
        content.show(Str(&cid.to_be_bytes()));
        if alternate.is_some() {
            content.end_marked_content();
        }
        Ok(())
    }

    fn embed(mut self, face: &Face, pdf: &mut Pdf, next: &mut Ref) -> io::Result<()> {
        let font = FontRef::new(&face.data).map_err(io::Error::other)?;
        let os2 = font.os2().ok();
        let bytes = subsetter::subset(&face.data, 0, &self.glyphs).map_err(io::Error::other)?;
        let subset = FontRef::new(&bytes).map_err(io::Error::other)?;
        let cff = subset.table_data(Tag::new(b"CFF "));
        let tag: String = blake3::hash(&bytes).as_bytes()[..6].iter().map(|v| (b'A' + v % 26) as char).collect();
        let name = format!("{tag}+{}", face.private_name);
        let name = Name(name.as_bytes());
        let (cid, descriptor, file, cmap) = (next.bump(), next.bump(), next.bump(), next.bump());
        pdf.type0_font(self.id)
            .base_font(name)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(cmap);
        // Both TrueType and CFF subsets have CIDs equal to the remapped
        // glyph IDs. Horizontal metrics describe each glyph at its own origin;
        // the next one is always positioned explicitly.
        let info = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };
        let scale = 1000.0 / face.upem;
        let mut descendant = pdf.cid_font(cid);
        descendant.base_font(name).system_info(info).font_descriptor(descriptor);
        if cff.is_some() {
            descendant.subtype(CidFontType::Type0);
        } else {
            descendant.subtype(CidFontType::Type2).cid_to_gid_map_predefined(Name(b"Identity"));
        }
        descendant.widths().consecutive(0, self.glyphs.remapped_gids().map(|g| face.h_advance(u32::from(g)) * scale));
        descendant.finish();

        let head = font.head().map_err(io::Error::other)?;
        let units = |v: i16| f32::from(v) * scale;
        let mut desc = pdf.font_descriptor(descriptor);
        desc.name(name)
            .flags(FontFlags::SYMBOLIC)
            .bbox(Rect::new(units(head.x_min()), units(head.y_min()), units(head.x_max()), units(head.y_max())))
            .italic_angle(font.post().map_or(0.0, |t| t.italic_angle().to_f32()))
            .ascent(face.ascender * 1000.0)
            .descent(face.descender * 1000.0)
            .cap_height(os2.and_then(|t| t.s_cap_height()).map_or(face.ascender * 1000.0, units))
            .stem_v(80.0);
        if let Some(cff) = cff {
            desc.font_file3(file);
            desc.finish();
            pdf.stream(file, &compress_to_vec_zlib(cff.as_bytes(), 6))
                .filter(Filter::FlateDecode)
                .pair(Name(b"Subtype"), Name(b"CIDFontType0C"));
        } else {
            desc.font_file2(file);
            desc.finish();
            pdf.stream(file, &compress_to_vec_zlib(&bytes, 6))
                .filter(Filter::FlateDecode)
                .pair(Name(b"Length1"), bytes.len() as i32);
        }

        // Ruby and marks belong to base clusters, not to source offsets.
        // Recover their ordinary kana and marks without replacing any
        // explicit mappings (particularly vertical forms and ligatures).
        if self.text.len() + 1 < usize::from(self.glyphs.num_gids()) {
            for (code, gid) in face.font.charmap().unicodes() {
                if let Some(cid) = self.glyphs.get(gid.to_u32() as u16)
                    && cid != 0
                    && let Some(c) = char::from_u32(code)
                {
                    self.text.entry(cid).or_insert_with(|| c.to_string());
                }
            }
        }
        let mut map = UnicodeCmap::new(Name(b"Ruqoku-UCS"), SystemInfo { ordering: Str(b"UCS"), ..info });
        for (cid, text) in self.text {
            map.pair_with_multiple(cid, text.chars());
        }
        pdf.stream(cmap, &compress_to_vec_zlib(&map.finish(), 6)).filter(Filter::FlateDecode);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontRegistry;
    use crate::proof::{Page, Picture};
    use ruqoku_core::font::FamilyId;
    use std::sync::Arc;

    #[test]
    fn preflight_and_encoder_check_the_fallback_only_when_a_page_uses_it() {
        use crate::{FaceSource, Family, FontClass};
        use write_fonts::FontBuilder;
        use write_fonts::from_obj::ToOwnedTable;
        use write_fonts::tables::os2::Os2;

        let dir = tempfile::TempDir::new().unwrap();
        let fonts = Arc::new(FontRegistry::bundled().unwrap());
        let primary = fonts.load(&FamilyId::Bundled("shippori-mincho".into()), 400).unwrap();
        let glyph = |face| Glyph {
            face,
            id: fonts.face(face).glyph_for('字').unwrap(),
            size: 12.,
            x: 40.,
            y: 50.,
            sideways: false,
            text: Some("字".into()),
        };
        let mut proof = Proof {
            pages: vec![Page { glyphs: vec![glyph(primary)], ..Page::default() }, Page::default()],
            fonts: fonts.clone(),
            width: 150.,
            height: 170.,
            title: String::new(),
            author: String::new(),
        };
        let base = fonts.face(primary);
        for (flags, restricted) in [(0x0002, true), (0x0100, true), (0x0200, true), (0x0004, false), (0x0008, false)] {
            let original = FontRef::new(&base.data).unwrap();
            let mut os2: Os2 = original.os2().unwrap().to_owned_table();
            os2.fs_type = flags;
            let mut builder = FontBuilder::new();
            builder.add_table(&os2).unwrap();
            builder.copy_missing_tables(original);
            let path = dir.path().join(format!("{flags}.ttf"));
            std::fs::write(&path, builder.build()).unwrap();
            let name = format!("Fallback {flags}");
            let id = FamilyId::Imported(name.clone());
            fonts
                .add_family(Family {
                    id: id.clone(),
                    name: name.clone(),
                    class: FontClass::Serif,
                    faces: vec![FaceSource::static_face(path, 0, 400)],
                })
                .unwrap();
            let fallback = fonts.load(&id, 400).unwrap();
            assert_eq!(restricted_font(&proof), None, "loaded but not used");
            proof.pages[1].glyphs.push(glyph(fallback));
            assert_eq!(restricted_font(&proof), restricted.then_some(name.clone()));
            if restricted {
                assert!(encode(&proof).unwrap_err().to_string().contains(&name));
            }
            proof.pages[1].glyphs.clear();
        }
    }

    #[test]
    fn pdf_embeds_both_bundled_outline_formats_and_interleaves_a_picture() {
        let fonts = Arc::new(FontRegistry::bundled().unwrap());
        let glyph = |family: &str, c: char, y: f32| {
            let face = fonts.load(&FamilyId::Bundled(family.into()), 400).unwrap();
            Glyph {
                face,
                id: fonts.face(face).glyph_for(c).unwrap(),
                size: 12.0,
                x: 110.0,
                y,
                sideways: false,
                text: Some(c.to_string()),
            }
        };
        let text = || Page {
            glyphs: vec![glyph("noto-serif-jp", '頁', 40.0), glyph("shippori-mincho", '字', 52.0)],
            ..Page::default()
        };
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="6"><rect width="4" height="6"/></svg>"#;
        let png = Arc::new(images::thumbnail_png(svg, 12).unwrap());
        let art =
            Page { picture: Some(Picture { png, x: 25.0, y: 10.0, width: 100.0, height: 150.0 }), ..Page::default() };
        let proof = Proof {
            pages: vec![text(), art, text()],
            fonts,
            width: 150.0,
            height: 170.0,
            title: "組版".into(),
            author: "鏤刻".into(),
        };
        let bytes = encode(&proof).unwrap();
        let doc = String::from_utf8_lossy(&bytes);
        assert!(doc.starts_with("%PDF-") && doc.trim_end().ends_with("%%EOF"));
        assert!(doc.contains("/Direction /R2L"));
        assert!(doc.contains("/MediaBox [0 0 150 170]"));
        assert!(doc.contains("/Count 3"));
        assert!(doc.contains("/Subtype /Image"));
        assert!(doc.contains("/Subtype /CIDFontType0C"));
        assert!(doc.contains("/FontFile2 "));
        assert_eq!(doc.matches("/ToUnicode ").count(), 2, "each subset is shared across the two text pages");

        let pdf = ruqoku_core::pdf::Document::open(bytes.into()).unwrap();
        assert_eq!(pdf.text().unwrap().text, "頁字\n\n頁字");
        let column = pdf.layer(0).unwrap();
        assert_eq!(column.glyphs.len(), 2);
        assert!(column.glyphs[0].bottom <= column.glyphs[1].top + 0.001);
        assert!(pdf.layer(1).unwrap().glyphs.is_empty());
        for page in 0..3 {
            let bitmap = pdf.render(page, 450).unwrap();
            assert!(bitmap.rgba.contains(&0), "page {page} has ink");
        }
    }

    #[test]
    fn reading_a_pdf_with_an_unembedded_japanese_font() {
        let mut pdf = Pdf::new();
        let name = Name(b"HeiseiMin-W3");
        let font = Ref::new(4);
        let cid = Ref::new(5);
        pdf.catalog(Ref::new(1)).pages(Ref::new(2));
        pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);
        pdf.type0_font(font).base_font(name).encoding_predefined(Name(b"UniJIS-UTF16-V")).descendant_font(cid);
        let info = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Japan1"), supplement: 5 };
        pdf.cid_font(cid).base_font(name).system_info(info).subtype(CidFontType::Type0);
        let mut page = pdf.page(Ref::new(3));
        page.parent(Ref::new(2)).contents(Ref::new(6)).media_box(Rect::new(0., 0., 100., 100.));
        page.resources().fonts().pair(Name(b"F"), font);
        page.finish();
        let mut ops = Content::new();
        let column: Vec<_> = "海辺".encode_utf16().flat_map(u16::to_be_bytes).collect();
        ops.begin_text().set_font(Name(b"F"), 20.).next_line(50., 90.).show(Str(&column)).end_text();
        pdf.stream(Ref::new(6), &ops.finish());

        let doc = ruqoku_core::pdf::Document::open(pdf.finish().into()).unwrap();
        assert_eq!(doc.text().unwrap().text, "海辺");
        let fonts = FontRegistry::bundled().unwrap();
        let doc = doc.with_japanese_fallback(move || {
            let face = fonts.load(&FamilyId::default(), 400).ok()?;
            Some(fonts.face(face).data.clone())
        });
        let bitmap = doc.render(0, 500).unwrap();
        for glyph in doc.layer(0).unwrap().glyphs {
            let ink = ((glyph.top * 500.) as usize..(glyph.bottom * 500.) as usize)
                .flat_map(|y| ((glyph.left * 500.) as usize..(glyph.right * 500.) as usize).map(move |x| y * 500 + x))
                .filter(|&i| bitmap.rgba[4 * i] < 128)
                .count();
            assert!(ink > 500, "{glyph:?} has only {ink} pixels of ink");
        }
    }

    #[test]
    fn sideways_text_rotates_about_the_same_baseline_and_keeps_distinct_spellings() {
        let face = FaceId(0);
        let mut font = Subset::new(Ref::new(1), face);
        let mut ops = Content::new();
        let mut glyph = Glyph { face, id: 10, size: 12.0, x: 20.0, y: 24.0, sideways: false, text: Some("fi".into()) };
        font.show(&mut ops, &glyph, 100.0).unwrap();
        glyph.sideways = true;
        glyph.text = Some("ﬁ".into());
        font.show(&mut ops, &glyph, 100.0).unwrap();
        let stream = ops.finish();
        let text = String::from_utf8_lossy(&stream);
        assert!(text.contains("1 0 0 1 20 76 Tm"));
        assert!(text.contains("0 -1 1 0 20 76 Tm"));
        assert!(text.contains("/ActualText"));
    }
}
