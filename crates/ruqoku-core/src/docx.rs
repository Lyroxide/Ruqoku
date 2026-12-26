//! An editable vertical Word document. Word lays the runs out on the
//! section's grid, not on a series of fixed pages taken from the preview.

use std::collections::HashMap;
use std::io::{self, Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::book::{Annotation, Block, Book, Paper, annotated_runs, illustration_only, xml};
use crate::doc::{ExplicitMark, Paragraph};
use crate::images;

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>
<Override PartName="/word/footer.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
</Types>"#;

const ROOT: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="document" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
<Relationship Id="core" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;

const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="styles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="settings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>
<Relationship Id="footer" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer.xml"/>
"#;

const SETTINGS: &str = r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:characterSpacingControl w:val="doNotCompress"/>
</w:settings>"#;

const FOOTER: &str = r#"<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:p><w:pPr><w:snapToGrid w:val="0"/><w:jc w:val="center"/><w:textDirection w:val="lrTb"/></w:pPr>
<w:fldSimple w:instr=" PAGE " w:dirty="true"><w:r><w:rPr><w:sz w:val="16"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple>
</w:p></w:ftr>"#;

const DOCUMENT: &str = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
 xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
 xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
 xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
 xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>"#;

fn part(zip: &mut ZipWriter<Cursor<Vec<u8>>>, name: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
    zip.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored))?;
    zip.write_all(data.as_ref())
}

/// Only generated chapter names are suitable for bookmarks. Working
/// titles stay out of the Word file, as they do out of the body text.
pub fn encode(book: &Book, paper: Paper, numbered: bool) -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    part(&mut zip, "[Content_Types].xml", TYPES)?;
    part(&mut zip, "_rels/.rels", ROOT)?;
    part(&mut zip, "word/settings.xml", SETTINGS)?;
    part(&mut zip, "word/footer.xml", FOOTER)?;
    let hps = (paper.size * 2.).round() as usize;
    part(&mut zip, "word/styles.xml", styles(hps))?;
    let mut metadata = String::from(
        r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
    );
    metadata.push_str(&format!("<dc:title>{}</dc:title>", xml(&book.title)));
    if !book.author.trim().is_empty() {
        metadata.push_str(&format!("<dc:creator>{}</dc:creator>", xml(&book.author)));
    }
    metadata.push_str("</cp:coreProperties>");
    part(&mut zip, "docProps/core.xml", metadata)?;

    let mut document = String::from(DOCUMENT);
    let mut rels = String::from(RELS);
    let mut images = HashMap::new();
    let mut drawing_id = 0;
    let mut tcy_id = 0;
    let mut first = true;
    let mut after_picture = false;
    for (index, chapter) in book.chapters.iter().enumerate() {
        for (i, block) in chapter.blocks.iter().enumerate() {
            let picture = matches!(block, Block::Illustration { .. });
            document.push_str("<w:p>");
            if !first && (i == 0 || picture || after_picture) {
                document.push_str("<w:pPr><w:pageBreakBefore/></w:pPr>");
            }
            if numbered && i == 0 && !illustration_only(&chapter.blocks) {
                document.push_str(&format!(
                    r#"<w:bookmarkStart w:id="{index}" w:name="{}"/><w:bookmarkEnd w:id="{index}"/>"#,
                    xml(&chapter.title)
                ));
            }
            match block {
                Block::Text(p) => paragraph(&mut document, book, p, hps, &mut tcy_id),
                Block::Illustration { alt, png } => {
                    drawing_id += 1;
                    let id = *images.entry(blake3::hash(png)).or_insert(drawing_id);
                    if id == drawing_id {
                        part(&mut zip, &format!("word/media/i{id}.png"), png.as_slice())?;
                        rels.push_str(&format!(
                            r#"<Relationship Id="i{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/i{id}.png"/>"#,
                        ));
                    }
                    document.push_str(&illustration(paper, png, alt, id, drawing_id)?);
                }
            }
            document.push_str("</w:p>\n");
            first = false;
            after_picture = picture;
        }
    }
    if first {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty document"));
    }
    rels.push_str("</Relationships>");
    document.push_str(&section(paper));
    document.push_str("</w:body></w:document>");
    part(&mut zip, "word/_rels/document.xml.rels", rels)?;
    part(&mut zip, "word/document.xml", document)?;
    Ok(zip.finish()?.into_inner())
}

fn styles(hps: usize) -> String {
    format!(
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:default="1" w:styleId="Normal">
<w:name w:val="Normal"/>
<w:pPr>
<w:widowControl w:val="0"/><w:kinsoku/><w:overflowPunct w:val="0"/>
<w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/><w:snapToGrid/>
<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/>
<w:jc w:val="both"/>
</w:pPr>
<w:rPr>
<w:rFonts w:ascii="MS Mincho" w:hAnsi="MS Mincho" w:eastAsia="MS Mincho"/>
<w:snapToGrid/><w:sz w:val="{hps}"/><w:lang w:val="ja-JP" w:eastAsia="ja-JP"/>
</w:rPr>
</w:style>
</w:styles>"#,
    )
}

fn section(paper: Paper) -> String {
    // Word measures character spacing relative to the Normal font. The
    // pitch is one em, hence no extra space. Divide the remaining twips
    // between the two margins without losing one to independent rounding.
    let twips = |pt: f32| (pt * 20.).round() as usize;
    let (w, h) = (twips(paper.width), twips(paper.height));
    let pitch = twips(paper.pitch);
    let spare_width = w - pitch * paper.columns;
    let spare_height = h - twips(paper.size) * paper.chars;
    let (left, top) = (spare_width / 2, spare_height / 2);
    let (right, bottom) = (spare_width - left, spare_height - top);
    let edge = top / 2;
    let orientation = if w > h { "landscape" } else { "portrait" };
    format!(
        r#"<w:sectPr>
<w:footerReference w:type="default" r:id="footer"/>
<w:pgSz w:w="{w}" w:h="{h}" w:orient="{orientation}"/>
<w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="{edge}" w:footer="{edge}" w:gutter="0"/>
<w:textDirection w:val="tbRl"/>
<w:docGrid w:type="linesAndChars" w:linePitch="{pitch}" w:charSpace="0"/>
</w:sectPr>"#,
    )
}

fn paragraph(out: &mut String, book: &Book, p: &Paragraph, hps: usize, tcy_id: &mut usize) {
    annotated_runs(p, book.tcy, book.standard_mark, |annotation, runs| {
        if let Annotation::Ruby(reading) = annotation {
            let small = hps.div_ceil(2);
            out.push_str(&format!(
                r#"<w:r><w:ruby><w:rubyPr>
<w:rubyAlign w:val="distributeSpace"/><w:hps w:val="{small}"/><w:hpsRaise w:val="{hps}"/>
<w:hpsBaseText w:val="{hps}"/><w:lid w:val="ja-JP"/>
</w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val="{small}"/></w:rPr>"#,
            ));
            text(out, reading);
            out.push_str("</w:r></w:rt><w:rubyBase>");
        }
        for run in runs {
            out.push_str("<w:r>");
            if run.tcy || matches!(annotation, Annotation::Emphasis(_)) {
                out.push_str("<w:rPr>");
                if let Annotation::Emphasis(mark) = annotation {
                    let shape = match mark {
                        ExplicitMark::SesameFilled | ExplicitMark::SesameOpen => "comma",
                        ExplicitMark::DotFilled | ExplicitMark::CircleFilled | ExplicitMark::TriangleFilled => "dot",
                        _ => "circle",
                    };
                    out.push_str(&format!(r#"<w:em w:val="{shape}"/>"#));
                }
                if run.tcy {
                    *tcy_id += 1;
                    out.push_str(&format!(r#"<w:eastAsianLayout w:id="{tcy_id}" w:vert="1" w:vertCompress="1"/>"#));
                }
                out.push_str("</w:rPr>");
            }
            text(out, run.text);
            out.push_str("</w:r>");
        }
        if matches!(annotation, Annotation::Ruby(_)) {
            out.push_str("</w:rubyBase></w:ruby></w:r>");
        }
    });
}

fn text(out: &mut String, s: &str) {
    for (i, fragment) in s.split('\t').enumerate() {
        if i > 0 {
            out.push_str("<w:tab/>");
        }
        if !fragment.is_empty() {
            out.push_str(r#"<w:t xml:space="preserve">"#);
            out.push_str(&xml(fragment));
            out.push_str("</w:t>");
        }
    }
}

fn illustration(paper: Paper, png: &[u8], alt: &str, image: usize, drawing: usize) -> io::Result<String> {
    let size = images::probe(png).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let (w, h) = (size.width as f32, size.height as f32);
    // Anchor to the page, not the vertical baseline. DrawingML uses 12,700 EMU per point.
    let scale = (paper.pitch * paper.columns as f32 / w).min(paper.size * paper.chars as f32 / h) * 12_700.;
    let (cx, cy) = ((scale * w).round() as u32, (scale * h).round() as u32);
    Ok(format!(
        r#"<w:r><w:drawing>
<wp:anchor simplePos="0" relativeHeight="{drawing}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">
<wp:simplePos x="0" y="0"/>
<wp:positionH relativeFrom="page"><wp:align>center</wp:align></wp:positionH>
<wp:positionV relativeFrom="page"><wp:align>center</wp:align></wp:positionV>
<wp:extent cx="{cx}" cy="{cy}"/><wp:wrapNone/>
<wp:docPr id="{drawing}" name="Illustration {drawing}" descr="{}"/>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
<pic:pic><pic:nvPicPr><pic:cNvPr id="{drawing}" name="i{image}.png"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill><a:blip r:embed="i{image}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>
</a:graphicData></a:graphic>
</wp:anchor></w:drawing></w:r>"#,
        xml(alt),
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use roxmltree::Document;
    use zip::ZipArchive;

    use super::*;
    use crate::book::{Chapter, Layout};
    use crate::notation::read_paragraph;
    use crate::settings::Tcy;

    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    fn manuscript() -> Book {
        let prose = |s| Block::Text(Arc::new(read_paragraph(s)));
        Book {
            identifier: String::new(),
            number: None,
            title: "<灯>".into(),
            author: String::new(),
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
            cover: None,
            chapters: vec![
                Chapter {
                    title: "序".into(),
                    blocks: vec![prose("　12時、｜海《うみ》と《《空》》。"), prose("後\t<&> ")],
                },
                Chapter { title: "結".into(), blocks: vec![prose("終")] },
            ],
        }
    }

    #[test]
    fn vertical_grid_exactly_fills_the_page_with_no_rounding_loss() {
        for layout in Layout::ALL {
            let paper = layout.paper();
            let bytes = encode(&manuscript(), paper, false).unwrap();
            let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
            let mut attr = |part, tag, key| {
                let xml = io::read_to_string(zip.by_name(part).unwrap()).unwrap();
                let doc = Document::parse(&xml).unwrap();
                let element = doc.descendants().find(|n| n.has_tag_name((W, tag))).unwrap();
                element.attribute((W, key)).unwrap().to_owned()
            };
            assert_eq!(attr("word/document.xml", "textDirection", "val"), "tbRl");
            assert_eq!(attr("word/document.xml", "docGrid", "type"), "linesAndChars");
            assert_eq!(attr("word/document.xml", "docGrid", "charSpace"), "0");
            let size = attr("word/styles.xml", "sz", "val").parse::<usize>().unwrap() * 10;
            let mut twips = |tag, key| attr("word/document.xml", tag, key).parse::<usize>().unwrap();
            let width = twips("pgSz", "w") - twips("pgMar", "left") - twips("pgMar", "right");
            let height = twips("pgSz", "h") - twips("pgMar", "top") - twips("pgMar", "bottom");
            assert_eq!(width, twips("docGrid", "linePitch") * paper.columns);
            assert_eq!(height, size * paper.chars);
        }
    }

    #[test]
    fn numbered_chapters_are_bookmarks_not_extra_paragraphs() {
        let mut book = manuscript();
        book.chapters[0].title = "第一話".into();
        book.chapters[1].title = "第二話".into();
        let contents = |numbered| {
            let bytes = encode(&book, Layout::Bunko.paper(), numbered).unwrap();
            let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
            io::read_to_string(zip.by_name("word/document.xml").unwrap()).unwrap()
        };
        assert!(!contents(false).contains("bookmark"));
        let xml = contents(true);
        let doc = Document::parse(&xml).unwrap();
        let paragraphs: Vec<_> = doc.descendants().filter(|n| n.has_tag_name((W, "p"))).collect();
        assert_eq!(paragraphs.len(), 3);
        for (i, name, id) in [(0, "第一話", "0"), (2, "第二話", "1")] {
            let marker = |tag| paragraphs[i].children().find(|n| n.has_tag_name((W, tag))).unwrap();
            assert_eq!(marker("bookmarkStart").attribute((W, "name")), Some(name));
            assert_eq!(marker("bookmarkStart").attribute((W, "id")), Some(id));
            assert_eq!(marker("bookmarkEnd").attribute((W, "id")), Some(id));
            assert!(!paragraphs[i].descendants().any(|n| n.text() == Some(name)));
        }
    }

    #[test]
    fn runs_and_illustrations_remain_editable_and_in_order() {
        let mut book = manuscript();
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 3).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let png = Arc::new(bytes.into_inner());
        book.chapters[0].blocks.insert(1, Block::Illustration { alt: "灯 & 月".into(), png: png.clone() });
        let bytes = encode(&book, Layout::Contest40.paper(), false).unwrap();
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut parts = HashMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            let name = entry.name().unwrap().into_owned();
            if name.ends_with(".png") {
                assert_eq!(name, "word/media/i1.png");
                let mut image = Vec::new();
                entry.read_to_end(&mut image).unwrap();
                assert_eq!(&image, png.as_ref());
                continue;
            }
            let xml = io::read_to_string(entry).unwrap();
            Document::parse(&xml).unwrap();
            parts.insert(name, xml);
        }
        assert!(parts["_rels/.rels"].contains("word/document.xml"));
        assert!(parts["word/_rels/document.xml.rels"].contains("media/i1.png"));
        assert!(parts["word/footer.xml"].contains(" PAGE "));
        assert!(!parts["docProps/core.xml"].contains("creator"));
        let doc = Document::parse(&parts["word/document.xml"]).unwrap();
        let paras: Vec<_> = doc.descendants().filter(|n| n.has_tag_name((W, "p"))).collect();
        assert_eq!(paras.len(), 4);
        let breaks: Vec<_> =
            paras.iter().map(|p| p.descendants().any(|n| n.has_tag_name((W, "pageBreakBefore")))).collect();
        assert_eq!(breaks, [false, true, true, true]);
        let element = |tag| paras[0].descendants().find(|n| n.has_tag_name((W, tag))).unwrap();
        assert_eq!(element("eastAsianLayout").attribute((W, "vertCompress")), Some("1"));
        assert_eq!(element("em").attribute((W, "val")), Some("comma"));
        let ruby_text = |tag| element(tag).descendants().find(|n| n.has_tag_name((W, "t"))).unwrap().text();
        assert_eq!(ruby_text("rt"), Some("うみ"));
        assert_eq!(ruby_text("rubyBase"), Some("海"));
        let drawing = paras[1].descendants().find(|n| n.has_tag_name("docPr")).unwrap();
        assert_eq!(drawing.attribute("descr"), Some("灯 & 月"));
        assert!(paras[2].descendants().any(|n| n.has_tag_name((W, "tab"))));
        assert!(paras[2].descendants().any(|n| n.text() == Some("<&> ")));
    }
}
