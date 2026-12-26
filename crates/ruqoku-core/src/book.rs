//! A publication snapshot. Project paths, editor notes and links never reach a writer.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::comments::{Comment, Kind};
use crate::doc::{Document, ExplicitMark, Mark, Paragraph, Pos, SpanKind};
use crate::export::Heading;
use crate::images::{self, ImageError};
use crate::project::{ImageSource, ItemId, Project};
use crate::settings::Tcy;
use crate::text;

pub struct Book {
    /// Tells this book from every other wherever it is published.
    pub identifier: String,
    /// The number on its cover, for a person to know it by. Two books begun in
    /// the same second have the same one.
    pub number: Option<String>,
    pub title: String,
    pub author: String,
    pub chapters: Vec<Chapter>,
    pub tcy: Tcy,
    pub standard_mark: ExplicitMark,
    pub cover: Option<Arc<Vec<u8>>>,
}

pub struct Chapter {
    pub title: String,
    pub blocks: Vec<Block>,
}

pub(crate) fn illustration_only(blocks: &[Block]) -> bool {
    !blocks.iter().any(|b| matches!(b, Block::Text(p) if !p.is_empty()))
        && blocks.iter().any(|b| matches!(b, Block::Illustration { .. }))
}

/// Source titles follow the same filtering as chapters, but stay out of
/// the book sent to the writers.
pub struct ChapterSet<'a> {
    pub chapters: Vec<Chapter>,
    pub source_titles: Vec<&'a str>,
}

/// Locate a caret in the publication, where a plate on a blank replaces
/// that paragraph and every other plate inserts one extra block.
pub fn block_position(doc: &Document, comments: &[Comment], caret: Pos) -> Pos {
    let mut at = doc.clamp(caret);
    let mut replaced = std::collections::HashSet::new();
    for c in comments {
        let para = c.start.para;
        if matches!(c.kind, Kind::Illustration(_))
            && para < caret.para
            && para < doc.len()
            && (!doc.para(para).is_empty() || !replaced.insert(para))
        {
            at.para += 1;
        }
    }
    at
}

pub enum Block {
    Text(Arc<Paragraph>),
    Illustration { alt: String, png: Arc<Vec<u8>> },
}

pub(crate) enum Annotation<'a> {
    Plain,
    Ruby(&'a str),
    Emphasis(ExplicitMark),
}

pub(crate) struct Run<'a> {
    pub text: &'a str,
    pub tcy: bool,
}

/// Keep a reading and its entire base together even when that base includes
/// horizontal-in-vertical runs. A group crossing an annotation stays vertical.
pub(crate) fn annotated_runs(
    p: &Paragraph,
    tcy: Tcy,
    standard_mark: ExplicitMark,
    mut emit: impl FnMut(Annotation, &[Run]),
) {
    let bounds = text::grapheme_boundaries(&p.text);
    let groups = text::tcy_groups(&p.text, &bounds, tcy, &p.spans);
    let mut turns = groups.iter().map(|r| bounds[r.start]..bounds[r.end]).peekable();
    let mut runs = Vec::new();
    let mut group = |range: Range<usize>, annotation: Annotation| {
        if range.is_empty() {
            return;
        }
        runs.clear();
        let mut start = range.start;
        while let Some(r) = turns.next_if(|r| r.end <= range.end) {
            debug_assert!(r.start >= start);
            if start < r.start {
                runs.push(Run { text: &p.text[start..r.start], tcy: false });
            }
            start = r.end;
            runs.push(Run { text: &p.text[r], tcy: true });
        }
        if start < range.end {
            runs.push(Run { text: &p.text[start..range.end], tcy: false });
        }
        emit(annotation, &runs);
    };
    let mut start = 0;
    for span in &p.spans {
        group(start..span.start, Annotation::Plain);
        let annotation = match &span.kind {
            SpanKind::Ruby(reading) => Annotation::Ruby(reading),
            SpanKind::Emphasis(Mark::Standard) => Annotation::Emphasis(standard_mark),
            SpanKind::Emphasis(Mark::Explicit(mark)) => Annotation::Emphasis(*mark),
        };
        group(span.range(), annotation);
        start = span.end;
    }
    group(start..p.len(), Annotation::Plain);
}

/// Only resolve project items. In particular a manuscript cannot supply a filesystem path.
pub struct Artwork {
    sources: HashMap<ItemId, ImageSource>,
    pub cover: Option<ImageSource>,
}

impl Artwork {
    pub fn new(project: &Project) -> Self {
        Self {
            sources: project
                .items()
                .filter(|it| it.image.is_some() && !project.in_trash(&it.id))
                .filter_map(|it| Some((it.id.clone(), project.image_source(&it.id)?)))
                .collect(),
            cover: project.manifest().cover.as_ref().map(|asset| project.memo_image(asset)),
        }
    }

    /// Normalise orientation, strip metadata, and rasterise untrusted SVG through the image decoder.
    pub fn png(source: &ImageSource) -> Result<Arc<Vec<u8>>, ImageError> {
        images::thumbnail_png(&source.read()?, 4800).map(Arc::new)
    }

    pub fn chapters<'a>(
        &self,
        documents: impl IntoIterator<Item = (&'a str, &'a Document, &'a [Comment])>,
        heading: Heading,
    ) -> Result<ChapterSet<'a>, (&'a str, ImageError)> {
        let mut pictures = HashMap::new();
        let mut chapters = Vec::new();
        let mut source_titles = Vec::new();
        let mut number = 0;
        for (title, doc, comments) in documents {
            let mut illustrations = comments
                .iter()
                .filter_map(|comment| match &comment.kind {
                    Kind::Illustration(id) => Some((doc.clamp(comment.start).para, id, &comment.body)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if doc.is_empty() && illustrations.is_empty() {
                continue;
            }
            illustrations.sort_by_key(|(at, ..)| *at);
            let mut illustrations = illustrations.into_iter().peekable();
            let mut blocks = Vec::new();
            for (i, p) in doc.paragraphs().iter().enumerate() {
                if !p.is_empty() || illustrations.peek().is_none_or(|(at, ..)| *at != i) {
                    blocks.push(Block::Text(p.clone()));
                }
                while let Some((_, id, alt)) = illustrations.next_if(|(at, ..)| *at == i) {
                    let picture = pictures
                        .entry(id)
                        .or_insert_with(|| self.sources.get(id).ok_or(ImageError::Missing).and_then(Self::png));
                    let png = picture.clone().map_err(|e| (title, e))?;
                    blocks.push(Block::Illustration { alt: alt.clone(), png });
                }
            }
            let label = if heading != Heading::Original && illustration_only(&blocks) {
                "挿絵".into()
            } else {
                number += 1;
                heading.title(title, number)
            };
            source_titles.push(title);
            chapters.push(Chapter { title: label, blocks });
        }
        Ok(ChapterSet { chapters, source_titles })
    }
}

/// Physical dimensions in points. The body is centred, with room above for a running head.
#[derive(Clone, Copy)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub pitch: f32,
    pub chars: usize,
    pub columns: usize,
    pub ruled: bool,
    pub running_title: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Bunko,
    B6,
    A5,
    Contest40,
    Contest42,
    Manuscript,
}

impl Layout {
    pub const ALL: [Self; 6] = [Self::Bunko, Self::B6, Self::A5, Self::Contest40, Self::Contest42, Self::Manuscript];

    pub fn key(self) -> &'static str {
        match self {
            Self::Bunko => "book.bunko",
            Self::B6 => "book.b6",
            Self::A5 => "book.a5",
            Self::Contest40 => "book.contest40",
            Self::Contest42 => "book.contest42",
            Self::Manuscript => "book.manuscript",
        }
    }

    pub fn paper(self) -> Paper {
        let (width, height, chars, columns, size, pitch) = match self {
            Self::Bunko => (105., 148., 42, 17, 8., 14.),
            Self::B6 => (128., 182., 42, 17, 10., 17.),
            Self::A5 => (148., 210., 42, 17, 11.5, 20.),
            Self::Contest40 => (297., 210., 40, 34, 12., 21.),
            Self::Contest42 => (210., 297., 42, 17, 16., 28.),
            Self::Manuscript => (297., 210., 20, 20, 22., 36.),
        };
        const MM: f32 = 72. / 25.4;
        Paper {
            width: width * MM,
            height: height * MM,
            size,
            pitch,
            chars,
            columns,
            ruled: self == Self::Manuscript,
            running_title: matches!(self, Self::Bunko | Self::B6 | Self::A5),
        }
    }
}

/// Safe in both character data and quoted attributes. Even escaped, some
/// control characters in a pasted manuscript aren't legal XML 1.0.
pub(crate) fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push(char::REPLACEMENT_CHARACTER),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;

    #[test]
    fn a_blank_holds_one_plate_and_missing_art_blocks_publication() {
        let doc = read_document("朝\n\n夜");
        let picture = |para| {
            let at = Pos::new(para, 0);
            let kind = Kind::Illustration(ItemId::parse("sunset").unwrap());
            Comment::new(&doc, at..at, kind, "夕焼け".into())
        };
        let notes = [picture(0), picture(1), picture(1)];
        assert_eq!(block_position(&doc, &notes, Pos::new(2, 0)), Pos::new(4, 0));
        let art = Artwork { sources: HashMap::new(), cover: None };
        let result = art.chapters([("駅での再会", &doc, notes.as_slice())], Heading::EpisodeKanji);
        assert!(matches!(result, Err(("駅での再会", ImageError::Missing))));
    }

    #[test]
    fn book_numbering_skips_empty_chapters_without_rewriting_prose() {
        let art = Artwork { sources: HashMap::new(), cover: None };
        let (first, empty, last) = (read_document("朝"), read_document(""), read_document("夜"));
        let ChapterSet { chapters, source_titles } = art
            .chapters(
                [("駅での再会", &first, &[][..]), ("下書き", &empty, &[][..]), ("別れ", &last, &[][..])],
                Heading::ChapterArabic,
            )
            .unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(source_titles, ["駅での再会", "別れ"]);
        assert_eq!(chapters[0].title, "第1章");
        assert_eq!(chapters[1].title, "第2章");
        assert!(matches!(&chapters[0].blocks[..], [Block::Text(p)] if p.text == "朝"));
    }
}
