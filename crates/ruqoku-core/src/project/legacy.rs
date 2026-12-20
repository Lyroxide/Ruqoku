//! The v1 reader and the one-time, locked conversion to a folder project.
//! Every destination and reference is computed before preparing the journal.
//! A prepare can be discarded. A commit can be replayed without the v1 index.
use super::storage::{self, Files, Index, Location, invalid};
use super::*;
use crate::timestamp::stamp_at;
use toml_edit::{DocumentMut, Item as Toml, TableLike, Value, value};

fn checked(root: &Path, path: &Path) -> io::Result<()> {
    if fsx::redirected_in(root, path) {
        return Err(io::Error::other(format!("not converting a link: {}", path.display())));
    }
    Ok(())
}

fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths: Vec<_> = match fs::read_dir(dir) {
        Ok(rd) => rd.map(|e| e.map(|e| e.path())).collect::<io::Result<_>>()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e),
    };
    paths.sort();
    Ok(paths)
}

pub(super) fn read(root: &Path, bytes: &[u8], lang: Lang, repairs: &mut Vec<Repair>) -> Result<Index, OpenError> {
    let d: DocumentMut =
        std::str::from_utf8(bytes).map_err(|_| invalid("not UTF-8"))?.parse().map_err(ManifestError::from)?;
    if d.get("format").and_then(Toml::as_integer) == Some(FORMAT) || d.contains_key("items") {
        return Err(invalid("a folder project needs project.toml").into());
    }
    let manifest = Manifest::from_document(d, lang)?;
    let cpath = root.join(COLLECTIONS);
    let collections = if !fsx::is_redirection(&cpath) && !cpath.exists() {
        CollectionsFile::default()
    } else {
        checked(root, &cpath)
            .and_then(|()| fs::read_to_string(&cpath))
            .ok()
            .and_then(|raw| CollectionsFile::from_toml(&raw).ok())
            .unwrap_or_else(|| {
                repairs.push(Repair { item: COLLECTIONS.into(), kind: RepairKind::CollectionsUnreadable });
                CollectionsFile::default()
            })
    };
    let mut items = HashMap::new();
    let mut files = Files::new();
    let old = root.join("items");
    checked(root, &old)?;
    let mut names = naming::Names::default();
    for dir in entries(&old)? {
        let name = dir.file_name().unwrap().to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if fsx::is_redirection(&dir) {
            repairs.push(Repair { item: name.into_owned(), kind: RepairKind::Redirection });
            continue;
        }
        if !dir.is_dir() {
            continue;
        }
        let Some(id) = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(ItemId::parse)
            .filter(|_| naming::portable(&name) && names.reserve(&name))
        else {
            repairs.push(Repair { item: name.into_owned(), kind: RepairKind::InvalidName });
            continue;
        };
        let meta = dir.join("item.toml");
        if !meta.exists()
            && entries(&dir)?.iter().all(|p| {
                p.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.starts_with('.') && s.ends_with(".tmp"))
            })
        {
            continue;
        }
        let parsed = checked(root, &meta)
            .and_then(|()| fs::read_to_string(&meta))
            .ok()
            .and_then(|raw| rescan::from_disk(&id, &raw).ok());
        let it = match parsed {
            Some((it, mismatch)) => {
                if mismatch {
                    repairs.push(Repair { item: name.into_owned(), kind: RepairKind::IdMismatch });
                }
                it
            }
            None => Item::new(id.clone(), ItemKind::Text, &lang.t("root.recovered"), None, "V".into()),
        };
        let primary = match (&it.kind, &it.image) {
            (ItemKind::Image, Some(ImageRef::File(asset))) => asset.as_str(),
            (ItemKind::Pdf, _) => PdfSource::FILE_NAME,
            _ => TextKind::Body.file_name(),
        };
        if fsx::is_redirection(&dir.join(primary)) {
            repairs.push(Repair { item: id.to_string(), kind: RepairKind::Redirection });
            continue;
        }
        files.insert(
            id.clone(),
            Location { path: dir.join(primary), directory: false, modified: modified(&meta), record: None },
        );
        items.insert(id, it);
    }
    Ok(Index { manifest, collections, items, files: Arc::new(files), missing: Default::default(), next_item: 1 })
}

#[derive(Default)]
struct Keys {
    map: HashMap<String, String>,
    used: naming::Names,
}

impl Keys {
    fn add(&mut self, id: &str, base: &str) {
        if naming::legacy_millis(id).is_some() && !self.map.contains_key(id) {
            self.map.insert(id.to_owned(), self.used.take_key(base));
        }
    }

    fn dated(&mut self, id: &str, prefix: &str) {
        if let Some(ms) = naming::legacy_millis(id) {
            let stamp = stamp_at(ms * 1000).unwrap_or_else(|| ms.to_string());
            self.add(id, &format!("{prefix}-{stamp}"));
        }
    }

    fn collect(&mut self, d: &DocumentMut) {
        for (key, prefix) in [
            ("labels", "label"),
            ("statuses", "status"),
            ("keywords", "keyword"),
            ("custom_fields", "field"),
            ("document_templates", "template"),
            ("collection", "collection"),
        ] {
            let Some(rows) = d.get(key).and_then(Toml::as_array_of_tables) else { continue };
            for row in rows {
                let name = row.get("name").or_else(|| row.get("title")).and_then(Toml::as_str).unwrap_or("");
                if let Some(id) = row.get("id").and_then(Toml::as_str) {
                    self.add(id, &format!("{prefix}-{}", naming::stem(name, "untitled")));
                }
                if let Some(opts) = row.get("options").and_then(Toml::as_array) {
                    for opt in opts.iter().filter_map(Value::as_inline_table) {
                        if let Some(id) = opt.get("id").and_then(Value::as_str) {
                            let name = opt.get("name").and_then(Value::as_str).unwrap_or("");
                            self.add(id, &format!("option-{}", naming::stem(name, "untitled")));
                        }
                    }
                }
            }
        }
    }

    fn lookup(&self, s: &str) -> Option<String> {
        for prefix in ["custom:", "collection:user:", ""] {
            if let Some(mapped) = s.strip_prefix(prefix).and_then(|v| self.map.get(v)) {
                return Some(format!("{prefix}{mapped}"));
            }
        }
        None
    }

    fn reference(&mut self, s: &str) -> Option<String> {
        // A deleted item can still be named by an unresolvable card link,
        // a collection filter or a trash restore location. Never re-use its
        // key for a new document or rewrite its occurrence in prose.
        let id = s.strip_prefix("custom:").or_else(|| s.strip_prefix("collection:user:")).unwrap_or(s);
        if !self.map.contains_key(id) {
            self.dated(id, "removed");
        }
        self.lookup(s)
    }

    fn replace(&mut self, v: &mut Value) {
        if let Some(new) = v.as_str().and_then(|s| self.reference(s)) {
            *v = Value::from(new);
        }
    }

    // Restrict substitution to reference fields. A title, story, rule query
    // or annotation can legitimately contain the same bytes as a former ID.
    fn table(&mut self, table: &mut dyn TableLike, context: &str) {
        let rule_ref = if context == "rules" {
            table.get("field").and_then(Toml::as_str).is_some_and(|v| {
                matches!(v, "location" | "names" | "label" | "status" | "keywords")
                    || (v.starts_with("custom:")
                        && matches!(table.get("op").and_then(Toml::as_str), Some("is" | "is_not")))
            })
        } else {
            false
        };
        let keys: Vec<_> = table.iter().map(|(k, _)| k.to_string()).collect();
        for k in keys {
            let v = table.get_mut(&k).unwrap();
            let reference = match context {
                "roots" => matches!(k.as_str(), "manuscript" | "research" | "trash"),
                "items" | "document_templates" => {
                    matches!(k.as_str(), "id" | "parent" | "label" | "status" | "document_template")
                }
                "collection" | "labels" | "statuses" | "keywords" | "custom_fields" | "options" => k == "id",
                "links" => k == "to",
                "trash" => k == "from_parent",
                "custom" => v.as_str().is_some_and(|s| self.map.get(s).is_some_and(|v| v.starts_with("option-"))),
                "rules" => k == "field" || (rule_ref && k == "value"),
                "comments" => matches!(k.as_str(), "id" | "target" | "target_note"),
                _ => false,
            };
            if reference && let Some(v) = v.as_value_mut() {
                self.replace(v);
            } else if let Some(a) = v.as_array_mut() {
                for v in a.iter_mut() {
                    if let Some(t) = v.as_inline_table_mut() {
                        self.table(t, &k);
                    } else if matches!(
                        (context, k.as_str()),
                        ("items" | "document_templates", "keywords") | ("collection", "items")
                    ) {
                        self.replace(v);
                    }
                }
            } else if let Some(t) = v.as_table_like_mut() {
                self.table(t, &k);
            } else if let Some(a) = v.as_array_of_tables_mut() {
                for t in a.iter_mut() {
                    self.table(t, &k);
                }
            }
            if matches!(context, "card" | "custom")
                && let Some(new) = self.reference(&k)
            {
                let old = table.remove(&k).unwrap();
                table.insert(&new, old);
            }
        }
    }

    fn workspace(&self, value: &mut serde_json::Value) {
        use serde_json::Value as J;
        match value {
            J::String(s) => {
                if let Some(mapped) = self.lookup(s) {
                    *s = mapped;
                }
            }
            J::Array(a) => {
                for child in a {
                    self.workspace(child);
                }
            }
            J::Object(o) => {
                for (k, mut v) in std::mem::take(o) {
                    self.workspace(&mut v);
                    o.insert(self.lookup(&k).unwrap_or(k), v);
                }
            }
            _ => {}
        }
    }

    fn history(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for line in bytes.split_inclusive(|&c| c == b'\n') {
            if let Ok(mut row) = serde_json::from_slice::<serde_json::Value>(line)
                && let Some(session) = row.get("session").and_then(|v| v.as_str())
            {
                self.dated(session, "session");
                if let Some(id) = self.lookup(session) {
                    row["session"] = id.into();
                    serde_json::to_writer(&mut out, &row).unwrap();
                    if line.ends_with(b"\n") {
                        out.push(b'\n');
                    }
                    continue;
                }
            }
            out.extend_from_slice(line);
        }
        out
    }
}

/// Personal templates saved by v1 can still contain label, custom-field
/// and document-template keys even after their tree has been re-keyed.
pub(super) fn template_keys(index: Vec<u8>) -> io::Result<Vec<u8>> {
    let mut doc: DocumentMut =
        std::str::from_utf8(&index).map_err(io::Error::other)?.parse().map_err(io::Error::other)?;
    let mut keys = Keys::default();
    keys.collect(&doc);
    keys.table(doc.as_table_mut(), "");
    Ok(doc.to_string().into_bytes())
}

struct Conversion<'a> {
    root: &'a Path,
    op: Operation,
    keys: Keys,
}

impl Conversion<'_> {
    fn transfer(&mut self, from: &Path, to: PathBuf, replacement: Option<Vec<u8>>) -> io::Result<()> {
        checked(self.root, from)?;
        checked(self.root, &to)?;
        if naming::occupied(&to) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, to.display().to_string()));
        }
        if let Some(bytes) = replacement {
            storage::create_file(&mut self.op, to, bytes);
            self.op.remove(from.to_owned());
        } else {
            self.op.move_file(from.to_owned(), to, journal::MissingSource::Required);
        }
        Ok(())
    }

    fn extras(&mut self, src: &Path, dest: &Path, primary: Option<&Path>) -> Result<(), OpenError> {
        checked(self.root, src)?;
        let mut stamps = HashMap::new();
        let mut latest = i64::MIN;
        for path in entries(src)? {
            let name = path.file_name().and_then(|s| s.to_str()).ok_or_else(|| invalid("non-UTF-8 file name"))?;
            if primary.is_some() && name == "item.toml" {
                // The backup covers every original we remove. Leave an
                // unreadable file or link untouched in the old location.
                if !fsx::is_redirection(&path) && path.is_file() && fs::File::open(&path).is_ok() {
                    self.op.remove(path);
                }
                continue;
            }
            checked(self.root, &path)?;
            if name.contains([':', '\\']) || name.chars().any(char::is_control) {
                return Err(invalid(format!("cannot move {}", path.display())).into());
            }
            if primary == Some(path.as_path()) {
                continue;
            }
            let mut target = dest.join(name);
            if path.is_dir() {
                self.extras(&path, &target, None)?;
                continue;
            }
            if !path.is_file() {
                return Err(invalid(format!("not a file: {}", path.display())).into());
            }
            let mut replacement = None;
            if primary.is_some()
                && name == COMMENTS_FILE
                && let Some(mut doc) = fs::read_to_string(&path).ok().and_then(|s| s.parse::<DocumentMut>().ok())
            {
                if let Some(rows) = doc.get("comments").and_then(Toml::as_array_of_tables) {
                    for row in rows {
                        for key in ["id", "target_note"] {
                            if let Some(id) = row.get(key).and_then(Toml::as_str) {
                                self.keys.dated(id, "note");
                            }
                        }
                    }
                }
                self.keys.table(doc.as_table_mut(), "");
                replacement = Some(doc.to_string().into_bytes());
            } else if src.ends_with("snapshots") {
                if let Some((old, ext)) = name.rsplit_once('.')
                    && let Some(ms) = naming::legacy_millis(old)
                    && matches!(ext, "txt" | "toml")
                {
                    let stamp = stamps.entry(old.to_owned()).or_insert_with(|| {
                        latest = (ms * 1000).max(latest + 1);
                        stamp_at(latest)
                    });
                    let stamp = stamp.as_ref().ok_or_else(|| invalid("invalid snapshot time"))?;
                    target = dest.join(format!("{stamp}.{ext}"));
                }
            } else if src.ends_with("history") && name.ends_with(".jsonl") {
                replacement = Some(self.keys.history(&fs::read(&path)?));
            }
            self.transfer(&path, target, replacement)?;
        }
        self.op.remove_empty(src.to_owned());
        Ok(())
    }

    fn local(&mut self) -> Result<(), OpenError> {
        let state = WorkspaceState::path_in(self.root);
        checked(self.root, &state)?;
        if state.exists()
            && let Ok(mut json) = serde_json::from_slice(&fs::read(&state)?)
        {
            self.keys.workspace(&mut json);
            storage::write(&mut self.op, state, serde_json::to_vec_pretty(&json).map_err(io::Error::other)?);
        }
        let recovery = self.root.join(".ruqoku/recovery");
        checked(self.root, &recovery)?;
        for file in entries(&recovery)? {
            if let Some((id, suffix)) = file.file_name().and_then(|s| s.to_str()).and_then(|s| s.split_once('.'))
                && let Some(new) = self.keys.reference(id)
            {
                self.transfer(&file, recovery.join(format!("{new}.{suffix}")), None)?;
            }
        }
        let thumbnails = self.root.join(".ruqoku/cache/thumbnails");
        checked(self.root, &thumbnails)?;
        for file in entries(&thumbnails)? {
            if let Some(name) = file.file_name().and_then(|s| s.to_str())
                && let Some((id, suffix)) = name.split_once('-')
                && naming::legacy_millis(id).is_some()
                && let Some(item) = ItemId::parse(id)
                && super::images::thumbnail_version(name, &item).is_some()
                && let Some(new) = self.keys.reference(id)
            {
                self.transfer(&file, thumbnails.join(format!("{new}-{suffix}")), None)?;
            }
        }
        let ignore = self.root.join(".gitignore");
        checked(self.root, &ignore)?;
        let mut rules = match fs::read_to_string(&ignore) {
            Ok(s) => s.lines().filter(|l| !matches!(*l, ".ruqoku/" | "/.ruqoku/")).map(|s| format!("{s}\n")).collect(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        rules.push_str(storage::IGNORE);
        storage::write(&mut self.op, ignore, rules.into_bytes());
        Ok(())
    }
}

impl Project {
    fn conversion(&self) -> Result<Operation, OpenError> {
        let root = &self.root;
        let items = self.ordered_items();
        let mut keys = Keys::default();
        let mut next = 1;
        for it in &items {
            if naming::legacy_millis(it.id.as_str()).is_none() {
                keys.used.reserve(it.id.as_str());
            }
        }
        for it in &items {
            if naming::legacy_millis(it.id.as_str()).is_none() {
                continue;
            }
            let key = if it.id == self.manifest.manuscript {
                "root-manuscript".into()
            } else if it.id == self.manifest.research {
                "root-research".into()
            } else if it.id == self.manifest.trash {
                "root-trash".into()
            } else if let Some(role) = it.root_role {
                format!("root-{}", crate::util::name_of(&role))
            } else {
                loop {
                    let name = ItemId::numbered(it.kind, next).to_string();
                    next += 1;
                    if keys.used.reserve(&name) {
                        keys.map.insert(it.id.to_string(), name);
                        break;
                    }
                }
                continue;
            };
            keys.add(it.id.as_str(), &key);
        }
        let mut files = storage::layout(root, &items, &Files::new(), &commands::Touched::default(), None);
        for (id, file) in &mut files {
            if let Some(old) = self.files.get(id) {
                file.modified = old.modified;
            }
        }
        let mut convert = Conversion { root, op: Operation::journaled(root, "convert"), keys };
        let encoded = storage::encode(root, &self.manifest, &self.collections, &items, &files, next);
        let mut d: DocumentMut = std::str::from_utf8(&encoded).unwrap().parse().map_err(ManifestError::from)?;
        convert.keys.collect(&d);
        convert.keys.table(d.as_table_mut(), "");
        if naming::legacy_millis(&self.manifest.id).is_some() {
            let project = naming::project_id(&self.manifest.title);
            d["id"] = value(&project);
            let original = root.canonicalize()?;
            let alias = format!(
                "{}\n{}\n",
                backup::project_key(&original, &project),
                backup::project_key(&original, &self.manifest.id)
            );
            storage::write(&mut convert.op, root.join(".ruqoku/backup-key"), alias.into_bytes());
        }
        let index = d.to_string().into_bytes();
        storage::parse(root, &index, self.lang)?;
        for it in items {
            let loc = &files[&it.id];
            if loc.directory {
                convert.op.make_dir(loc.path.clone());
            }
            let old = self.files.get(&it.id).map(|loc| loc.path.as_path());
            let copy = it.kind.has_text() || matches!(it.image, Some(ImageRef::File(_))) || it.kind == ItemKind::Pdf;
            let src = old.filter(|_| copy);
            if let Some(bytes) = storage::shortcut(it) {
                storage::create_file(&mut convert.op, loc.path.clone(), bytes);
            } else if let Some(file) = src.filter(|p| p.is_file()) {
                convert.transfer(file, loc.primary(), None)?;
            } else if it.kind == ItemKind::Text {
                storage::create_file(&mut convert.op, loc.primary(), vec![]);
            }
            let from = self.item_dir(&it.id);
            let new = convert.keys.lookup(it.id.as_str()).unwrap_or_else(|| it.id.to_string());
            let to = root.join(storage::ATTACHMENTS).join(new);
            if old.is_some() && from.is_dir() {
                convert.extras(&from, &to, Some(src.unwrap_or(&from)))?;
            }
        }
        // An interrupted creation can leave an empty item directory after
        // stale temp cleanup. It had no metadata to load or convert.
        let old_items = root.join("items");
        for dir in entries(&old_items)? {
            if let Some(id) = dir.file_name().and_then(|n| n.to_str()).and_then(ItemId::parse)
                && !self.files.contains_key(&id)
                && naming::portable(id.as_str())
                && !fsx::is_redirection(&dir)
                && fsx::is_empty_dir(&dir)
            {
                convert.op.remove_empty(dir);
            }
        }
        convert.op.remove_empty(old_items);
        for name in ["memo-images", "history"] {
            convert.extras(&root.join(name), &root.join(DATA).join(name), None)?;
        }
        convert.local()?;
        storage::create_file(&mut convert.op, root.join(MANIFEST), index);
        let collections = root.join(COLLECTIONS);
        if !fsx::is_redirection(&collections) && collections.is_file() && fs::File::open(&collections).is_ok() {
            convert.op.remove(collections);
        }
        convert.op.remove(root.join(LEGACY_MANIFEST));
        Ok(convert.op)
    }

    pub(super) fn convert_legacy(&mut self, c: &dyn fsx::Committer) -> Result<(), OpenError> {
        let mut op = self.conversion()?;
        backup::before_conversion(&self.root, &op)?;
        journal::run(&mut op, c, &mut vec![]).map_err(|e| {
            let error = match e {
                journal::OpError::Failed(crate::save_queue::WriteError::Io { kind, message }) => {
                    io::Error::new(kind, message)
                }
                journal::OpError::Failed(e) => io::Error::other(e),
                journal::OpError::Crashed => io::ErrorKind::Interrupted.into(),
            };
            if op.committed() { OpenError::Recovery(error) } else { OpenError::Io(error) }
        })?;
        let path = self.root.join(MANIFEST);
        let (raw, meta) = fsx::read_with_meta(&path)?;
        let index = storage::parse(&self.root, &raw, self.lang)?;
        self.queue.fingerprints().note_read(&path, Some((&raw, &meta)));
        self.manifest = index.manifest;
        self.collections = index.collections;
        self.items = index.items;
        self.files = index.files;
        self.missing = index.missing;
        self.publish_files();
        self.next_item = index.next_item;
        self.legacy = false;
        self.recovered = None;
        self.rebuild_children();
        Ok(())
    }
}
