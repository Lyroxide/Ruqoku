use crate::endings::Endings;
use crate::lexicon::Lexicon;
use crate::nearby::Nearby;
use crate::terms::Terms;
use crate::{Book, Report, Scene, Settings, Word, text};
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
    // A homograph such as つまり can be a crutch in one sentence and
    // the stem of 詰まる in another. Don't merge those occurrences.
    const VISIBLE: usize = 0;
    const IGNORED: usize = 3;
    let mut indices: [[HashMap<String, usize>; 4]; 2] = Default::default();
    let mut positions = Vec::new();
    let mut terms = Terms::default();
    let mut readings = Vec::with_capacity(book.scenes.len());
    for (id, doc) in book.scenes.into_iter().enumerate() {
        checkpoint()?;
        readings.push(text::Readings::from_document(id, &doc, !pack.is_empty())?);
        report.scenes.push(Scene { doc, ..Scene::default() });
    }
    // A later chapter can supply an explicit label or corroborate a split noun.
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
            let pieces = lexicon.pieces(id, part, hints, |surface| {
                // Reuse the exact word index, including the writer's ignored
                // words. An unrelated scene must not supply evidence.
                [VISIBLE, IGNORED].iter().any(|&bucket| {
                    indices[0][bucket]
                        .get(surface)
                        .and_then(|&i| report.words[i].hits.last())
                        .is_some_and(|h| h.scene as usize == id)
                })
            });
            terms.scan(id, part, &pieces);
            if let Some(matcher) = &labels {
                terms.labelled(id, part, &pieces, matcher, true);
            }
            if let Some(matcher) = &lexicon.joins {
                terms.labelled(id, part, &pieces, matcher, false);
            }
            nearby.scan(id, part, &pieces, base, &positions);
            for piece in pieces {
                let word = &part.text[piece.start..piece.end];
                let normalized = piece.base.as_deref().unwrap_or(word);
                let index = &mut indices[usize::from(piece.style)][match piece.hidden {
                    None => VISIBLE,
                    Some("common") => 1,
                    Some("name") => 2,
                    _ => IGNORED,
                }];
                let key = if normalized == word {
                    std::borrow::Cow::Borrowed(word)
                } else {
                    std::borrow::Cow::Owned(format!("{word}\0{normalized}"))
                };
                let idx = match index.get(key.as_ref()) {
                    Some(&idx) => idx,
                    None => {
                        let idx = report.words.len();
                        report.words.push(Word {
                            text: word.to_owned(),
                            base: normalized.to_owned(),
                            style: piece.style,
                            hidden: piece.hidden,
                            hits: Vec::new(),
                        });
                        index.insert(key.into_owned(), idx);
                        idx
                    }
                };
                report.words[idx].hits.push(part.hit(id, piece.start, piece.end));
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
