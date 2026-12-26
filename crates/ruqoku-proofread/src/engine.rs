use crate::endings::Endings;
use crate::lexicon::{Lexicon, Piece};
use crate::nearby::Nearby;
use crate::terms::Terms;
use crate::{Book, Hit, Report, Scene, Settings, Word, text};
use std::collections::HashMap;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("Scan cancelled")]
    Cancelled,
    #[error("Document at index {0} contains a NUL character")]
    Nul(usize),
    #[error("Document at index {0} exceeds the 64 MiB text limit")]
    TooLarge(usize),
    #[error(transparent)]
    Settings(#[from] crate::SettingsError),
    #[error("{0}")]
    InvalidInput(String),
}

#[derive(Default)]
struct WordIndex {
    words: Vec<Word>,
    by_surface: HashMap<String, Vec<usize>>,
}

impl WordIndex {
    fn seen_as_word_in(&self, surface: &str, scene: usize) -> bool {
        self.by_surface.get(surface).is_some_and(|uses| {
            uses.iter().any(|&i| {
                let word = &self.words[i];
                !word.style
                    && matches!(word.hidden, None | Some("ignored"))
                    && word.base == surface
                    && word.hits.last().is_some_and(|h| h.scene as usize == scene)
            })
        })
    }

    fn record(&mut self, surface: &str, piece: Piece, hit: Hit) {
        let base = piece.base.as_deref().unwrap_or(surface);
        if let Some(uses) = self.by_surface.get(surface) {
            for &i in uses {
                let word = &mut self.words[i];
                if word.base == base && word.style == piece.style && word.hidden == piece.hidden {
                    word.hits.push(hit);
                    return;
                }
            }
        }
        self.by_surface.entry(surface.to_owned()).or_default().push(self.words.len());
        self.words.push(Word {
            text: surface.to_owned(),
            base: piece.base.unwrap_or_else(|| surface.to_owned()),
            style: piece.style,
            hidden: piece.hidden,
            hits: vec![hit],
        });
    }
}

/// The report retains each document so hits can be checked against the live text.
/// An empty pack selects just the bundled rules.
pub fn analyze(book: Book, settings: &Settings, pack: &str) -> Result<Report, ScanError> {
    analyze_cancellable(book, settings, pack, || false)
}

/// Check for cancellation between documents and passages. Never publish a partial report.
pub fn analyze_cancellable(
    book: Book,
    settings: &Settings,
    pack: &str,
    cancelled: impl Fn() -> bool,
) -> Result<Report, ScanError> {
    let checkpoint = || if cancelled() { Err(ScanError::Cancelled) } else { Ok(()) };
    checkpoint()?;
    settings.validate()?;
    if book.scenes.is_empty() {
        return Err(ScanError::InvalidInput("No documents to analyze".into()));
    }
    if book.scenes.len() > u32::MAX as usize {
        return Err(ScanError::InvalidInput("Too many documents to analyze".into()));
    }
    let mut lexicon = Lexicon::new(&book.names, settings).map_err(ScanError::InvalidInput)?;
    let mut report = Report {
        scenes: Vec::with_capacity(book.scenes.len()),
        extra_quotes: settings.extra_quotes,
        ..Report::default()
    };
    let mut index = WordIndex::default();
    let mut positions = Vec::new();
    let mut terms = Terms::default();
    let mut readings = Vec::with_capacity(book.scenes.len());
    for (id, doc) in book.scenes.into_iter().enumerate() {
        checkpoint()?;
        readings.push(text::Readings::from_document(id, &doc, !pack.is_empty())?);
        report.scenes.push(Scene { doc, ..Scene::default() });
    }
    let labels = lexicon.labels(&report.scenes);
    checkpoint()?;
    let shared = lexicon.shared_joins(&report.scenes, &readings);
    for (id, (scene, hints)) in report.scenes.iter_mut().zip(&readings).enumerate() {
        checkpoint()?;
        lexicon.learn_joins(scene, hints, &shared);
        let mut endings = Endings::new(settings.ending_run);
        let mut nearby = Nearby::new(settings);
        let marks = text::visit(id, &scene.doc, settings.infer_continuations, settings.extra_quotes, |part| {
            checkpoint()?;
            let base = (scene.narration.letters + scene.dialogue.letters) as u32;
            let counts = if part.quoted { &mut scene.dialogue } else { &mut scene.narration };
            counts.measure(part.text, &mut positions);
            counts.sentences += endings.scan(id, part);
            let pieces = lexicon.pieces(id, part, hints, |surface| index.seen_as_word_in(surface, id));
            terms.scan(id, part, &pieces);
            if let Some(matcher) = &labels {
                terms.labelled(id, part, &pieces, matcher, true);
            }
            if let Some(matcher) = &lexicon.joins {
                terms.labelled(id, part, &pieces, matcher, false);
            }
            nearby.scan(id, part, &pieces, base, &positions);
            for piece in pieces {
                let hit = part.hit(id, piece.start, piece.end);
                index.record(&part.text[piece.start..piece.end], piece, hit);
            }
            Ok(())
        })?;
        scene.unmatched_quotes = marks.unmatched.len();
        scene.unmatched_marks = marks.unmatched;
        scene.continued_marks = marks.continued;
        scene.dash_marks = marks.dash;
        nearby.finish(&mut report.repeats);
        endings.finish(&mut report.endings);
        report.narration.add(scene.narration);
        report.dialogue.add(scene.dialogue);
    }
    checkpoint()?;
    report.words = index.words;
    report.pack_groups =
        lexicon.add_pack(pack, &report.words, &report.scenes, &readings).map_err(ScanError::InvalidInput)?;
    checkpoint()?;
    report.terms = terms.finish(&mut lexicon.groups);
    report.spellings = lexicon.groups;
    report.spellings.retain(|g| !g.uncertain.is_empty() || g.forms.iter().any(|f| !f.hits.is_empty()));
    report.spellings.sort_by_cached_key(|g| {
        let total = g.forms.iter().map(|f| f.hits.len()).sum::<usize>();
        let peak = g.forms.iter().map(|f| f.hits.len()).max().unwrap_or(0);
        (std::cmp::Reverse(total > peak), std::cmp::Reverse(peak), g.label.clone())
    });
    report.words.sort_by(|a, b| b.hits.len().cmp(&a.hits.len()).then(a.text.cmp(&b.text)));
    report.repeats.sort_by(|a, b| {
        b.hits
            .len()
            .cmp(&a.hits.len())
            .then(a.distance.cmp(&b.distance))
            .then(b.text.len().cmp(&a.text.len()))
            .then(a.text.cmp(&b.text))
    });
    Ok(report)
}
