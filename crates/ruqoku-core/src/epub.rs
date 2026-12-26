//! A reflowable EPUB 3. Each illustration has its own horizontal spine
//! item so a reader's font size never changes which paragraphs it separates.

use std::collections::HashMap;
use std::io::{self, Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::book::{Annotation, Block, Book, Chapter, annotated_runs, xml};
use crate::doc::{ExplicitMark, Paragraph};
use crate::settings::Tcy;
use crate::timestamp::Timestamp;

const CONTAINER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="EPUB/package.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

const CSS: &str = r#"html.vertical {
  -epub-writing-mode: vertical-rl;
  -webkit-writing-mode: vertical-rl;
  writing-mode: vertical-rl;
  font-family: serif;
  line-height: 1.8;
  line-break: strict;
}
body, p { margin: 0; padding: 0; }
p { white-space: pre-wrap; text-indent: 0; }
ruby { -webkit-ruby-position: before; ruby-position: over; }
rt { font-size: 50%; }
.tcy {
  -epub-text-combine: horizontal;
  -webkit-text-combine: horizontal;
  -webkit-text-combine-upright: all;
  text-combine-upright: all;
}
html.plate, .plate body {
  -epub-writing-mode: horizontal-tb;
  -webkit-writing-mode: horizontal-tb;
  writing-mode: horizontal-tb;
  width: 100%;
  height: 100%;
}
.plate body { display: flex; align-items: center; justify-content: center; text-align: center; }
.plate img { max-width: 100%; max-height: 100%; }
"#;

pub fn encode(book: &Book) -> io::Result<Vec<u8>> {
    if book.chapters.iter().all(|chapter| chapter.blocks.is_empty()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty EPUB spine"));
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("mimetype", options)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", options)?;
    zip.write_all(CONTAINER.as_bytes())?;
    zip.start_file("EPUB/style.css", options)?;
    zip.write_all(CSS.as_bytes())?;
    for mark in ExplicitMark::ALL {
        let c = mark.char();
        writeln!(
            zip,
            ".m{} {{ -epub-text-emphasis: '{c}'; -webkit-text-emphasis: '{c}'; text-emphasis: '{c}'; }}",
            c as u32
        )?;
    }

    let mut manifest = String::new();
    let mut spine = String::new();
    let mut toc = String::new();
    let mut images = HashMap::new();
    let mut part = 1;
    // The cover is a plate like any other, except for its metadata and
    // omission from the table of contents.
    let cover = book.cover.as_ref().map(|png| Chapter {
        title: "表紙".into(),
        blocks: vec![Block::Illustration { alt: "表紙".into(), png: png.clone() }],
    });
    let chapters = book.chapters.iter().enumerate().map(|(i, chapter)| (i + 1, chapter));
    for (number, chapter) in cover.iter().map(|c| (0, c)).chain(chapters) {
        if chapter.blocks.is_empty() {
            continue;
        }
        let title = if chapter.title.trim().is_empty() { format!("第{number}章") } else { xml(&chapter.title) };
        if number != 0 {
            toc.push_str(&format!(r#"<li><a href="s{part}.xhtml">{title}</a></li>"#));
        }
        let prose = |a: &Block, b: &Block| matches!((a, b), (Block::Text(_), Block::Text(_)));
        for blocks in chapter.blocks.chunk_by(prose) {
            let (class, body) = match &blocks[0] {
                Block::Illustration { alt, png } => {
                    let hash = blake3::hash(png);
                    let id = *images.entry(hash).or_insert(part);
                    if id == part {
                        zip.start_file(format!("EPUB/i{id}.png"), options)?;
                        zip.write_all(png)?;
                        let props = if number == 0 { r#" properties="cover-image""# } else { "" };
                        manifest
                            .push_str(&format!(r#"<item id="i{id}" href="i{id}.png" media-type="image/png"{props}/>"#));
                    }
                    ("plate", format!(r#"<img src="i{id}.png" alt="{}"/>"#, xml(alt)))
                }
                Block::Text(_) => {
                    let mut body = String::new();
                    for block in blocks {
                        if let Block::Text(p) = block {
                            paragraph(&mut body, p, book.tcy, book.standard_mark);
                        }
                    }
                    ("vertical", body)
                }
            };
            zip.start_file(format!("EPUB/s{part}.xhtml"), options)?;
            xhtml(&mut zip, &title, class, &body)?;
            manifest
                .push_str(&format!(r#"<item id="s{part}" href="s{part}.xhtml" media-type="application/xhtml+xml"/>"#));
            spine.push_str(&format!(r#"<itemref idref="s{part}"/>"#));
            part += 1;
        }
    }
    zip.start_file("EPUB/nav.xhtml", options)?;
    let nav = format!(r#"<nav epub:type="toc"><h1>目次</h1><ol>{toc}</ol></nav>"#);
    xhtml(&mut zip, "目次", "vertical", &nav)?;

    let title = if book.title.trim().is_empty() { "無題".into() } else { xml(&book.title) };
    let mut creator = String::new();
    if !book.author.trim().is_empty() {
        creator = format!("<dc:creator>{}</dc:creator>", xml(&book.author));
    }
    // The first identifier is the one readers tell books apart by.
    let number = book.number.as_ref().map(|n| format!("\n<dc:identifier>{}</dc:identifier>", xml(n))).unwrap_or_default();
    zip.start_file("EPUB/package.opf", options)?;
    write!(
        zip,
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book-id" xml:lang="ja">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="book-id">{}</dc:identifier>{number}
<dc:title>{title}</dc:title>{creator}
<dc:language>ja</dc:language>
<meta property="dcterms:modified">{}</meta>
</metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="css" href="style.css" media-type="text/css"/>
{manifest}
</manifest>
<spine page-progression-direction="rtl">{spine}</spine>
</package>"#,
        xml(&book.identifier),
        Timestamp::now(),
    )?;
    Ok(zip.finish()?.into_inner())
}

fn xhtml(zip: &mut impl Write, title: &str, class: &str, body: &str) -> io::Result<()> {
    write!(
        zip,
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja" lang="ja" class="{class}">
<head><title>{title}</title><link rel="stylesheet" type="text/css" href="style.css"/></head>
<body>{body}</body></html>"#,
    )
}

fn paragraph(out: &mut String, p: &Paragraph, tcy: Tcy, standard_mark: ExplicitMark) {
    if p.is_empty() {
        out.push_str("<p><br/></p>\n");
        return;
    }
    out.push_str("<p>");
    annotated_runs(p, tcy, standard_mark, |annotation, runs| {
        match annotation {
            Annotation::Plain => {}
            Annotation::Ruby(_) => out.push_str("<ruby>"),
            Annotation::Emphasis(mark) => out.push_str(&format!(r#"<span class="m{}">"#, mark.char() as u32)),
        }
        for run in runs {
            if run.tcy {
                out.push_str(r#"<span class="tcy">"#);
                out.push_str(run.text);
                out.push_str("</span>");
            } else {
                out.push_str(&xml(run.text));
            }
        }
        match annotation {
            Annotation::Plain => {}
            Annotation::Ruby(reading) => {
                out.push_str("<rt>");
                out.push_str(&xml(reading));
                out.push_str("</rt></ruby>");
            }
            Annotation::Emphasis(_) => out.push_str("</span>"),
        }
    });
    out.push_str("</p>\n");
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use roxmltree::Document;
    use zip::ZipArchive;

    use super::*;
    use crate::notation::read_paragraph;

    #[test]
    fn a_reader_can_follow_the_spine_and_contents_through_an_illustration() {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 3).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let png = Arc::new(bytes.into_inner());
        let art = || Block::Illustration { alt: "海と\"空\"".into(), png: png.clone() };
        let text = |s| Block::Text(Arc::new(read_paragraph(s)));
        let mut book = Book {
            identifier: "urn:uuid:0a1b2c3d-0000-8000-8000-000000000001".into(),
            number: Some("urn:rqbn:2-261220-76868-4".into()),
            title: "灯<&>".into(),
            author: "海 & 空".into(),
            cover: None,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
            chapters: vec![
                Chapter {
                    title: "第一章 & 序".into(),
                    blocks: vec![text("　｜駅《え&き》に《《着く》》。"), text(""), art(), text("後<半>\u{1f}")],
                },
                Chapter { title: "次".into(), blocks: vec![art(), text("終")] },
            ],
        };
        let bytes = encode(&book).unwrap();
        assert_eq!(&bytes[30..58], b"mimetypeapplication/epub+zip", "no extra field before the MIME type");
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.by_index(0).unwrap().compression(), CompressionMethod::Stored);
        let mut files = HashMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            files.insert(f.name().unwrap().into_owned(), data);
        }
        let parse = |name: &str| Document::parse(std::str::from_utf8(&files[name]).unwrap()).unwrap();
        let container = parse("META-INF/container.xml");
        let opf = parse(container.descendants().find_map(|n| n.attribute("full-path")).unwrap());
        let unique = opf.root_element().attribute("unique-identifier");
        let identifiers: Vec<_> = opf
            .descendants()
            .filter(|n| n.has_tag_name("identifier"))
            .map(|n| (n.attribute("id"), n.text().unwrap()))
            .collect();
        assert_eq!(
            identifiers,
            [(unique, "urn:uuid:0a1b2c3d-0000-8000-8000-000000000001"), (None, "urn:rqbn:2-261220-76868-4")]
        );
        assert!(unique.is_some());
        assert_eq!(opf.descendants().find(|n| n.has_tag_name("title")).unwrap().text(), Some("灯<&>"));
        assert_eq!(opf.descendants().find(|n| n.has_tag_name("creator")).unwrap().text(), Some("海 & 空"));
        let mut manifest = HashMap::new();
        for item in opf.descendants().filter(|n| n.has_tag_name("item")) {
            let href = item.attribute("href").unwrap();
            assert!(files.contains_key(&format!("EPUB/{href}")));
            manifest.insert(item.attribute("id").unwrap(), href);
        }
        let spine = opf.descendants().find(|n| n.has_tag_name("spine")).unwrap();
        assert_eq!(spine.attribute("page-progression-direction"), Some("rtl"));
        let order: Vec<_> = spine.children().filter_map(|n| n.attribute("idref")).map(|id| manifest[id]).collect();
        assert_eq!(order, ["s1.xhtml", "s2.xhtml", "s3.xhtml", "s4.xhtml", "s5.xhtml"]);
        let toc = parse("EPUB/nav.xhtml");
        let links: Vec<_> =
            toc.descendants().filter_map(|n| n.attribute("href")).filter(|s| s.ends_with(".xhtml")).collect();
        assert_eq!(links, ["s1.xhtml", "s4.xhtml"]);
        let before = parse("EPUB/s1.xhtml");
        assert_eq!(before.root_element().attribute("class"), Some("vertical"));
        assert!(std::str::from_utf8(&files["EPUB/style.css"]).unwrap().contains("writing-mode: vertical-rl"));
        assert_eq!(before.descendants().find(|n| n.has_tag_name("rt")).unwrap().text(), Some("え&き"));
        assert_eq!(before.descendants().find(|n| n.has_tag_name("span")).unwrap().text(), Some("着く"));
        assert!(before.descendants().any(|n| n.has_tag_name("br")));
        for path in ["EPUB/s2.xhtml", "EPUB/s4.xhtml"] {
            let plate = parse(path);
            let image = plate.descendants().find(|n| n.has_tag_name("img")).unwrap();
            assert_eq!(image.attribute("alt"), Some("海と\"空\""));
            assert_eq!(image.attribute("src"), Some("i2.png"), "refer to one shared picture");
        }
        assert_eq!(&files["EPUB/i2.png"], png.as_ref());
        let after = parse("EPUB/s3.xhtml");
        assert_eq!(after.descendants().find(|n| n.has_tag_name("p")).unwrap().text(), Some("後<半>\u{fffd}"));
        book.cover = Some(png);
        let mut zip = ZipArchive::new(Cursor::new(encode(&book).unwrap())).unwrap();
        let opf = io::read_to_string(zip.by_name("EPUB/package.opf").unwrap()).unwrap();
        let metadata = Document::parse(&opf).unwrap();
        let image = metadata.descendants().find(|n| n.attribute("properties") == Some("cover-image")).unwrap();
        assert_eq!(image.attribute("href"), Some("i1.png"));
        let nav = io::read_to_string(zip.by_name("EPUB/nav.xhtml").unwrap()).unwrap();
        assert!(nav.contains("s2.xhtml") && !nav.contains("s1.xhtml"));
        book.chapters.clear();
        assert_eq!(encode(&book).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn only_whole_isolated_groups_turn_and_the_reader_still_gets_the_original_text() {
        let p = read_paragraph("12時、123分、!?、A34、56B、｜78《ななはち》、9《《0》》");
        for (mode, expected) in [
            (Tcy::Off, vec![]),
            (Tcy::TwoDigits, vec!["12", "!?", "78"]),
            (Tcy::UpToThreeDigits, vec!["12", "123", "!?", "78"]),
        ] {
            let mut out = String::new();
            paragraph(&mut out, &p, mode, ExplicitMark::SesameFilled);
            let doc = Document::parse(&out).unwrap();
            let groups: Vec<_> =
                doc.descendants().filter(|n| n.attribute("class") == Some("tcy")).filter_map(|n| n.text()).collect();
            assert_eq!(groups, expected);
            let base: String = doc
                .descendants()
                .filter(|n| n.is_text() && !n.parent().unwrap().has_tag_name("rt"))
                .filter_map(|n| n.text())
                .collect();
            assert_eq!(base, p.text);
        }
    }
}
