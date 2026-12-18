//! One physical layout for the editor proof and PDF, in points from the top left.

use std::sync::Arc;

use ruqoku_core::book::{Block, Book, Paper};
use ruqoku_core::doc::{Paragraph, Pos};
use ruqoku_core::images;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text::Strictness;

use crate::{Engine, FaceId, FontRegistry, GlyphKind, Layer, ParagraphLayout, Style};

pub struct Proof {
    pub fonts: Arc<FontRegistry>,
    pub pages: Vec<Page>,
    pub width: f32,
    pub height: f32,
    pub title: String,
    pub author: String,
}

#[derive(Default)]
pub struct Page {
    pub chapter: usize,
    pub start: Pos,
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
    pub picture: Option<Picture>,
}

pub struct Glyph {
    pub face: FaceId,
    pub id: u32,
    pub size: f32,
    pub x: f32,
    pub y: f32,
    pub sideways: bool,
    /// None for annotations. Only the first glyph of a base cluster carries its spelling.
    pub text: Option<String>,
}

pub struct Rule {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub weight: f32,
}

pub struct Picture {
    pub png: Arc<Vec<u8>>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum ProofError {
    #[error("missing glyph: {0}")]
    Missing(String),
    #[error("{title}: reading does not fit on {base}")]
    Reading { title: String, base: String },
    #[error(transparent)]
    Image(#[from] images::ImageError),
}

pub struct Typesetter {
    pub engine: Arc<Engine>,
    pub chain: Vec<FaceId>,
    pub strictness: Strictness,
    pub hanging: bool,
}

// Shape at a constant em so screen minimums for ruby never alter print metrics.
const EM: f32 = 32.;

impl Typesetter {
    pub fn paginate(&self, book: &Book, paper: Paper) -> Result<Proof, ProofError> {
        let k = paper.size / EM;
        let style = Style {
            mode: WritingMode::Vertical,
            chain: self.chain.clone(),
            size: EM,
            pitch: paper.pitch / k,
            letter_spacing: 0.,
            line_length: paper.chars as f32 * EM,
            strictness: self.strictness,
            hanging: paper.running_title && self.hanging,
            tcy: book.tcy,
            standard_mark: book.standard_mark,
        };
        let left = (paper.width - paper.columns as f32 * paper.pitch) / 2.;
        let top = (paper.height - paper.chars as f32 * paper.size) / 2.;
        let mut pages = Vec::new();
        for (chapter, section) in book.chapters.iter().enumerate() {
            let mut used = 0;
            for (para, block) in section.blocks.iter().enumerate() {
                let text = match block {
                    Block::Illustration { png, .. } => {
                        let info = images::probe(png)?;
                        let (w, h) = (info.width as f32, info.height as f32);
                        let fit = ((paper.width - 2. * left) / w).min((paper.height - 2. * top) / h);
                        let (width, height) = (w * fit, h * fit);
                        let picture = Picture {
                            x: (paper.width - width) / 2.,
                            y: (paper.height - height) / 2.,
                            width,
                            height,
                            png: png.clone(),
                        };
                        pages.push(Page {
                            chapter,
                            start: Pos::new(para, 0),
                            picture: Some(picture),
                            ..Page::default()
                        });
                        used = 0;
                        continue;
                    }
                    Block::Text(p) => p,
                };
                let layout = self.engine.layout_paragraph(text, &style, !paper.running_title);
                if let Some(r) = layout.rubies.iter().find(|r| r.truncated) {
                    let base = text.text[text.spans[r.span].range()].chars().take(32).collect();
                    return Err(ProofError::Reading { title: section.title.clone(), base });
                }
                let first = if used == 0 { pages.len() } else { pages.len() - 1 };
                for (i, line) in layout.lines.iter().enumerate() {
                    if (used + i) % paper.columns == 0 {
                        let mut page = Page { chapter, start: Pos::new(para, line.start), ..Page::default() };
                        if paper.ruled {
                            page.grid(paper, left, top);
                        }
                        pages.push(page);
                    }
                }
                // The shaper emits the base first, then annotations. Route both by their
                // owning line rather than assuming the glyphs arrive in page order.
                for (line, mut glyph) in positioned(text, &layout, k, style.mode)? {
                    let column = used + line;
                    glyph.x += paper.width - left - (column % paper.columns) as f32 * paper.pitch;
                    glyph.y += top;
                    pages[first + column / paper.columns].glyphs.push(glyph);
                }
                used = (used + layout.lines.len()) % paper.columns;
            }
        }
        let heading = Style { mode: WritingMode::Horizontal, pitch: EM, line_length: 1e8, ..style };
        for (i, page) in pages.iter_mut().enumerate() {
            if page.picture.is_some() {
                continue;
            }
            let size = (paper.size * 0.61).clamp(5.5, 10.);
            let mut head = |s: &str, center: bool| -> Result<(), ProofError> {
                let text = Paragraph::new(s);
                let layout = self.engine.layout(&text, &heading);
                let scale = (size / EM).min((paper.width * 0.6) / layout.lines[0].extent);
                let width = layout.lines[0].extent * scale;
                let x = if center {
                    (paper.width - width) / 2.
                } else if i % 2 == 0 {
                    left
                } else {
                    paper.width - left - width
                };
                for (_, mut g) in positioned(&text, &layout, scale, heading.mode)? {
                    g.x += x;
                    g.y += (top - size) / 2.;
                    page.glyphs.push(g);
                }
                Ok(())
            };
            head(&(i + 1).to_string(), false)?;
            if paper.running_title {
                head(&book.chapters[page.chapter].title, true)?;
            }
        }
        Ok(Proof {
            fonts: self.engine.fonts.clone(),
            pages,
            width: paper.width,
            height: paper.height,
            title: book.title.clone(),
            author: book.author.clone(),
        })
    }
}

fn positioned(
    text: &Paragraph,
    layout: &ParagraphLayout,
    scale: f32,
    mode: WritingMode,
) -> Result<Vec<(usize, Glyph)>, ProofError> {
    let mut out = Vec::with_capacity(layout.glyphs.len());
    let mut previous = None;
    let mut digit = 0;
    for (index, g) in layout.glyphs.iter().enumerate() {
        match &g.kind {
            GlyphKind::Tofu(c) => return Err(ProofError::Missing(c.to_string())),
            GlyphKind::Emoji(s) => return Err(ProofError::Missing(s.to_string())),
            _ => {}
        }
        let i = g.cluster as usize;
        let cluster = &layout.clusters[i];
        let line = cluster.line as usize;
        let source = (g.layer == Layer::Base).then(|| {
            let repeated = previous == Some(i);
            previous = Some(i);
            if cluster.tcy.is_some() {
                digit = if repeated { digit + 1 } else { 0 };
                let c = layout.clusters.get(i + digit).unwrap_or(cluster);
                text.text[c.start as usize..c.end as usize].to_string()
            } else if repeated {
                String::new()
            } else {
                // A ligature can own several graphemes. Tabs have no ink of their own.
                let end = layout.glyphs[index + 1..]
                    .iter()
                    .take_while(|next| next.layer == Layer::Base)
                    .find(|next| next.cluster != g.cluster)
                    .map_or(text.len(), |next| layout.clusters[next.cluster as usize].start as usize);
                text.text[cluster.start as usize..end].trim_end_matches('\t').to_string()
            }
        });
        let block = g.block - line as f32 * layout.pitch;
        let (x, y) = match mode {
            WritingMode::Horizontal => (g.inline, block),
            WritingMode::Vertical => (-block, g.inline),
        };
        out.push((
            line,
            Glyph {
                face: g.face,
                id: g.glyph,
                size: g.size * scale,
                x: x * scale,
                y: y * scale,
                sideways: g.kind == GlyphKind::Sideways,
                text: source,
            },
        ));
    }
    Ok(out)
}

impl Page {
    fn grid(&mut self, paper: Paper, left: f32, top: f32) {
        let bottom = paper.height - top;
        for column in 0..paper.columns {
            let x = left + column as f32 * paper.pitch;
            for x in [x, x + paper.size] {
                self.rules.push(Rule { x1: x, x2: x, y1: top, y2: bottom, weight: 0.45 });
            }
            for row in 0..=paper.chars {
                let y = top + row as f32 * paper.size;
                self.rules.push(Rule { x1: x, x2: x + paper.size, y1: y, y2: y, weight: 0.35 });
            }
        }
    }
}
