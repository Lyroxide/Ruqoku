//! The visible tree is made of regular files and folders. Only facts a
//! directory cannot express (order, metadata, links, etc.) need the index.
use super::*;
use crate::journal::MissingSource;
use toml_edit::{ArrayOfTables, DocumentMut, Item as Toml, value};

pub(super) const FOLDER_BODY: &str = "本文.txt";
pub(super) const IGNORE: &str = ".ruqoku/*\n!.ruqoku/data/\n";
pub(super) const ATTACHMENTS: &str = ".ruqoku/data/attachments";
const SIGNATURE: &str = "# Ruqoku project\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub path: PathBuf,
    pub directory: bool,
    pub modified: Option<Timestamp>,
    pub record: Option<Arc<str>>,
}

impl Location {
    pub fn primary(&self) -> PathBuf {
        if self.directory { self.path.join(FOLDER_BODY) } else { self.path.clone() }
    }
}

pub(super) type Files = HashMap<ItemId, Location>;
pub(super) type Missing = std::collections::BTreeMap<ItemId, (Item, Location)>;

/// Missing items are not part of the editable tree, but discovery still
/// matches a returning file by path or by its local file identity.
pub(super) fn scan_files(files: &Arc<Files>, missing: &Missing) -> Arc<Files> {
    let mut all = files.clone();
    if !missing.is_empty() {
        let entries = Arc::make_mut(&mut all);
        let active: HashSet<_> = files.values().map(|loc| &loc.path).collect();
        for (id, (_, loc)) in missing {
            if !active.contains(&loc.path) {
                entries.insert(id.clone(), loc.clone());
            }
        }
    }
    all
}

pub(super) struct Index {
    pub manifest: Manifest,
    pub collections: CollectionsFile,
    pub items: HashMap<ItemId, Item>,
    pub files: Arc<Files>,
    pub missing: Missing,
    pub next_item: u64,
}

pub(super) fn invalid(s: impl Into<String>) -> ManifestError {
    ManifestError::InvalidTree(s.into())
}

pub(super) fn parse(root: &Path, bytes: &[u8], lang: Lang) -> Result<Index, ManifestError> {
    let mut d: DocumentMut = std::str::from_utf8(bytes).map_err(|_| invalid("not UTF-8"))?.parse()?;
    let version = d.get("format").and_then(Toml::as_integer);
    let rows = d.remove("items");
    let mut c = match d.remove("collection_settings") {
        Some(settings) => {
            DocumentMut::from(settings.into_table().map_err(|_| invalid("expected [collection_settings]"))?)
        }
        None => DocumentMut::new(),
    };
    if let Some(collection) = d.remove("collection") {
        if !collection.is_array_of_tables() {
            return Err(invalid("expected [[collection]]"));
        }
        c["collection"] = collection;
    }
    let collections = CollectionsFile::from_document(c);
    let next_item = d.get("next_item").and_then(Toml::as_integer).unwrap_or(1).max(1) as u64;
    let manifest = Manifest::from_document(d, lang)?;
    if version != Some(FORMAT) {
        return Err(invalid("unexpected project index version"));
    }
    if manifest.manuscript == manifest.research
        || manifest.manuscript == manifest.trash
        || manifest.research == manifest.trash
    {
        return Err(invalid("project roots must be distinct"));
    }
    let rows = rows.and_then(|t| t.into_array_of_tables().ok()).ok_or_else(|| invalid("missing [[items]]"))?;
    let mut items = HashMap::with_capacity(rows.len());
    let mut files = Files::with_capacity(rows.len());
    let mut missing = Missing::new();
    let mut paths = HashSet::new();
    let mut keys = HashSet::new();
    for mut row in rows {
        let id =
            row.get("id").and_then(Toml::as_str).and_then(ItemId::parse).ok_or_else(|| invalid("invalid item id"))?;
        if !naming::portable(id.as_str()) || !keys.insert(naming::folded(id.as_str())) {
            return Err(invalid(format!("unsupported or duplicate item id {id}")));
        }
        let path = row.remove("path").ok_or_else(|| invalid(format!("{id}: missing path")))?;
        let path = path.as_str().ok_or_else(|| invalid(format!("{id}: invalid path")))?;
        let absent = row.remove("missing").and_then(|v| v.as_bool()).unwrap_or(false);
        if path.split('/').any(|s| !naming::portable(s))
            || path
                .split('/')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(MANIFEST) || s.eq_ignore_ascii_case(LEGACY_MANIFEST))
            || (!absent && !paths.insert(naming::folded(path)))
        {
            return Err(invalid(format!("{id}: unsafe or duplicate path {path}")));
        }
        let modified = Timestamp::from_toml(row.remove("modified").as_ref());
        let directory = row.remove("directory").and_then(|v| v.as_bool()).unwrap_or(false);
        let unknown = row.get("kind").and_then(Toml::as_str).and_then(crate::util::from_name::<ItemKind>).is_none();
        let original_kind = unknown.then(|| row.remove("kind"));
        if unknown {
            row["kind"] = value(if path.to_ascii_lowercase().ends_with(".txt") { "text" } else { "folder" });
        }
        let mut item = Item::from_document(id.clone(), DocumentMut::from(row)).map_err(invalid)?;
        if let Some(kind) = original_kind {
            item.toml.remove("kind");
            if let Some(kind) = kind {
                item.toml["kind"] = kind;
            }
        }
        item.memory_only = unknown;
        let directory = match item.kind {
            ItemKind::Root | ItemKind::Folder => true,
            ItemKind::Text => directory,
            _ => false,
        };
        let location = Location { path: root.join(path), directory, modified, record: None };
        if item.kind == ItemKind::Image
            && item.image.is_none()
            && !item.toml.get("image").is_some_and(|i| i.get("link").is_some())
        {
            item.image = copied_image(&location.path);
        }
        if absent {
            if item.kind == ItemKind::Root || location.path.parent() == Some(root) {
                return Err(invalid(format!("{id}: a root cannot be marked missing")));
            }
            missing.insert(id, (item, location));
        } else {
            files.insert(id.clone(), location);
            items.insert(id, item);
        }
    }
    let roots: HashSet<_> =
        files.iter().filter(|(id, _)| items[*id].kind == ItemKind::Root).map(|(_, loc)| loc.path.as_path()).collect();
    let active = files.iter().map(|(id, loc)| (id, &items[id], loc));
    let absent = missing.iter().map(|(id, (item, loc))| (id, item, loc));
    for (id, item, loc) in active.chain(absent) {
        if loc.directory && item.kind.has_text() {
            let body = journal::relative(root, &loc.primary()).expect("inside project");
            if paths.contains(&naming::folded(&body)) {
                return Err(invalid(format!("{id}: reserved path {body}")));
            }
        }
        if (item.kind == ItemKind::Root) != (loc.path.parent() == Some(root)) {
            return Err(invalid(format!("{id}: expected a top-level folder or a file within one")));
        }
        if !loc.path.ancestors().any(|p| roots.contains(p)) {
            return Err(invalid(format!("{id}: path is outside the project tree")));
        }
        if !loc.directory {
            let ext = loc.path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
            let valid = match item.kind {
                ItemKind::Image => ext.eq_ignore_ascii_case("link") || copied_image(&loc.path).is_some(),
                ItemKind::Webpage => ext.eq_ignore_ascii_case("url"),
                ItemKind::Pdf => ext.eq_ignore_ascii_case("pdf"),
                ItemKind::Text => ext.eq_ignore_ascii_case("txt"),
                _ => false,
            };
            if !valid {
                return Err(invalid(format!("{id}: wrong file extension")));
            }
        }
    }
    Ok(Index { manifest, collections, items, files: Arc::new(files), missing, next_item })
}

fn item_record(root: &Path, it: &Item, loc: &Location) -> String {
    format_record(root, it, loc, it.to_document().into_table())
}

fn format_record(root: &Path, it: &Item, loc: &Location, mut row: toml_edit::Table) -> String {
    row["path"] = value(journal::relative(root, &loc.path).expect("inside project"));
    if it.kind == ItemKind::Text && loc.directory {
        row["directory"] = value(true);
    }
    if let Some(t) = loc.modified {
        row["modified"] = t.to_toml();
    }
    if matches!(it.image, Some(ImageRef::File(_)))
        && let Some(table) = row.get_mut("image").and_then(Toml::as_table_mut)
    {
        // The visible file is the copy. There is no second asset path.
        table.remove("file");
        if table.is_empty() {
            row.remove("image");
        }
    }
    let mut d = DocumentMut::new();
    let mut rows = ArrayOfTables::new();
    rows.push(row);
    d["items"] = Toml::ArrayOfTables(rows);
    manifest::place(d.as_table_mut(), None);
    d.to_string()
}

pub(super) fn encode(
    root: &Path,
    manifest: &Manifest,
    collections: &CollectionsFile,
    items: &[&Item],
    files: &Files,
    next_item: u64,
) -> Vec<u8> {
    let mut d = manifest.to_document();
    d["next_item"] = value(next_item as i64);
    let mut settings = collections.to_document();
    if let Some(cols) = settings.remove("collection") {
        d["collection"] = cols;
    }
    if !settings.is_empty() {
        // Retain unknown top-level settings from a v1 collections file
        // without mixing them into the project's own namespace.
        d["collection_settings"] = Toml::Table(settings.into_table());
    }
    manifest::place(d.as_table_mut(), None);
    // File managers can identify our index by content without claiming
    // an unrelated project's project.toml.
    let mut out = d.to_string();
    if !out.starts_with(SIGNATURE) {
        out.insert_str(0, SIGNATURE);
    }
    // A legal TOML array of tables can be streamed one whole entry at a
    // time. Editing one label needn't format every scene all over again.
    for it in items {
        let loc = &files[&it.id];
        let fresh;
        let record = match &loc.record {
            Some(saved) => saved.as_ref(),
            None => {
                fresh = item_record(root, it, loc);
                &fresh
            }
        };
        if !record.starts_with('\n') {
            out.push('\n');
        }
        out.push_str(record);
    }
    out.into_bytes()
}

pub(super) fn copied_image(path: &Path) -> Option<ImageRef> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "svg") {
        return None;
    }
    Some(ImageRef::File(AssetName::parse(&format!("asset.{ext}"))?))
}

fn extension(item: &Item, directory: bool) -> String {
    match (&item.kind, &item.image) {
        _ if directory => "",
        (ItemKind::Image, Some(ImageRef::Link(_))) => ".link",
        (ItemKind::Image, Some(ImageRef::File(name))) => {
            let ext = name.as_str().rsplit_once('.').map_or("png", |(_, e)| e);
            return format!(".{ext}");
        }
        (ItemKind::Image, _) => ".png",
        (ItemKind::Pdf, _) => ".pdf",
        (ItemKind::Webpage, _) => ".url",
        _ => ".txt",
    }
    .into()
}

pub(super) fn shortcut(it: &Item) -> Option<Vec<u8>> {
    match (&it.image, &it.webpage) {
        (Some(ImageRef::Link(path)), _) => Some(format!("{}\n", path.display()).into_bytes()),
        (_, Some(page)) => Some(format!("[InternetShortcut]\nURL={}\n", page.url.as_ref()?.as_str()).into_bytes()),
        _ => None,
    }
}

/// Allocate names only for new or explicitly changed entries. In particular,
/// removing a sibling must never renumber the rest of a writer's files.
pub(super) fn layout(
    root: &Path,
    items: &[&Item],
    old: &Files,
    changed: &commands::Touched,
    project: Option<&Project>,
) -> Files {
    let mut parents: HashSet<_> = items.iter().filter_map(|i| i.parent.as_ref()).collect();
    if let Some(p) = project {
        parents.extend(p.missing.values().filter_map(|(it, _)| it.parent.as_ref()));
    }
    let before: HashMap<_, _> = changed.items.iter().filter_map(|(id, it)| Some((id, it.as_ref()?))).collect();
    let mut names = HashMap::<Option<&ItemId>, naming::Names>::new();
    let mut keep = HashSet::new();
    let directory = |it: &Item| matches!(it.kind, ItemKind::Root | ItemKind::Folder) || parents.contains(&it.id);
    for &it in items {
        if let Some(prev) = old.get(&it.id)
            && directory(it) == prev.directory
            && it.parent.as_ref().is_none_or(|id| old.get(id).is_some_and(|p| prev.path.parent() == Some(&p.path)))
            && before.get(&it.id).is_none_or(|b| {
                b.parent == it.parent
                    && (b.title == it.title
                        || naming::item_stem(it.kind, &b.title) == naming::item_stem(it.kind, &it.title))
                    && extension(b, prev.directory) == extension(it, prev.directory)
            })
        {
            keep.insert(&it.id);
        } else {
            names.entry(it.parent.as_ref()).or_default();
        }
    }
    if let Some(roots) = names.get_mut(&None) {
        roots.reserve(MANIFEST);
        roots.reserve(LEGACY_MANIFEST);
    }
    // A new document must not claim the path (and later the contents)
    // of a sibling which is still arriving from another computer.
    if let Some(p) = project {
        for (it, loc) in p.missing.values() {
            if let Some(siblings) = names.get_mut(&it.parent.as_ref()) {
                siblings.reserve(&loc.path.file_name().unwrap().to_string_lossy());
            }
        }
    }
    for &it in items {
        if it.kind.has_text()
            && let Some(names) = names.get_mut(&Some(&it.id))
        {
            names.reserve(FOLDER_BODY);
        }
        if keep.contains(&it.id)
            && let Some(names) = names.get_mut(&it.parent.as_ref())
        {
            names.reserve(&old[&it.id].path.file_name().unwrap().to_string_lossy());
        }
    }
    let mut files = Files::with_capacity(items.len());
    let mut scanned = HashSet::new();
    let vacating = project.filter(|_| !names.is_empty()).map(|p| p.queue.vacating_paths()).unwrap_or_default();
    for &it in items {
        let parent = it.parent.as_ref().map_or(root, |p| &files[p].path);
        let dir = directory(it);
        let prev = old.get(&it.id);
        let path = if keep.contains(&it.id) {
            parent.join(prev.unwrap().path.file_name().unwrap())
        } else {
            let siblings = names.entry(it.parent.as_ref()).or_default();
            if scanned.insert(it.parent.as_ref())
                && !fsx::redirected_in(root, parent)
                && let Ok(rd) = fs::read_dir(parent)
            {
                for entry in rd.flatten() {
                    if !vacating.contains(&entry.path()) && prev.is_none_or(|l| l.path != entry.path()) {
                        siblings.reserve(&entry.file_name().to_string_lossy());
                    }
                }
            }
            let stem = naming::item_stem(it.kind, &it.title);
            let ext = extension(it, dir);
            let name = siblings.file(&stem, &ext, |n| {
                let path = parent.join(n);
                prev.is_none_or(|l| l.directory != dir || (l.path != path && !fsx::case_alias(&l.path, &path)))
                    && naming::occupied(&path)
                    && !vacating.contains(&path)
            });
            parent.join(name)
        };
        let modified = prev.and_then(|l| l.modified).or(it.created);
        let record = prev
            .filter(|o| o.path == path && o.directory == dir && !it.memory_only && !before.contains_key(&it.id))
            .and_then(|o| o.record.clone());
        files.insert(it.id.clone(), Location { path, directory: dir, modified, record });
    }
    files
}

pub(super) fn create(
    root: &Path,
    manifest: &Manifest,
    collections: &CollectionsFile,
    items: &[Item],
    texts: &[(ItemId, TextKind, &str)],
) -> io::Result<()> {
    fsx::create_dir_durable(root)?;
    let ordered: Vec<_> = items.iter().collect();
    let files = layout(root, &ordered, &Files::new(), &commands::Touched::default(), None);
    fsx::write_atomic(&root.join(".gitignore"), IGNORE.as_bytes())?;
    for it in items {
        let file = &files[&it.id];
        if file.directory {
            fsx::create_dir_durable(&file.path)?;
        }
        if it.kind == ItemKind::Text {
            fsx::write_atomic(&file.primary(), b"")?;
        }
        if let Some(bytes) = shortcut(it) {
            fsx::write_atomic(&file.path, &bytes)?;
        }
    }
    for (id, kind, text) in texts {
        if text.is_empty() {
            continue;
        }
        let path = match kind {
            TextKind::Body => files[id].primary(),
            _ => root.join(ATTACHMENTS).join(id).join(kind.file_name()),
        };
        fsx::create_dir_durable(fsx::parent_dir(&path))?;
        fsx::write_atomic(&path, text.as_bytes())?;
    }
    // Publish the index last: a partial creation is not an openable project.
    let mut index = encode(root, manifest, collections, &ordered, &files, 1);
    if manifest.from_older_template() {
        index = legacy::template_keys(index)?;
    }
    fsx::write_atomic(&root.join(MANIFEST), &index)?;
    Ok(())
}

pub(super) fn write(op: &mut Operation, path: PathBuf, bytes: Vec<u8>) {
    op.write(path, Folder::Item { create: true }, Content::Bytes(Arc::new(bytes)));
}

pub(super) fn create_file(op: &mut Operation, path: PathBuf, bytes: Vec<u8>) {
    op.create_file(path, Content::Bytes(Arc::new(bytes)));
}

impl Project {
    pub(super) fn allocate_id(&mut self, kind: ItemKind) -> ItemId {
        loop {
            let id = ItemId::numbered(kind, self.next_item);
            self.next_item += 1;
            if !self.items.contains_key(&id)
                && !self.missing.contains_key(&id)
                && !naming::occupied(&self.item_dir(&id))
            {
                return id;
            }
        }
    }

    pub(super) fn ordered_items(&self) -> Vec<&Item> {
        self.roots().iter().flat_map(|r| self.subtree(r)).map(|id| &self.items[&id]).collect()
    }

    pub(super) fn index_bytes(&self) -> Vec<u8> {
        let mut items = self.ordered_items();
        items.retain(|it| !it.memory_only || !it.toml.is_empty());
        let mut index = encode(&self.root, &self.manifest, &self.collections, &items, &self.files, self.next_item);
        for (it, loc) in self.missing.values() {
            let mut row = it.to_document().into_table();
            row["missing"] = value(true);
            index.push(b'\n');
            index.extend_from_slice(format_record(&self.root, it, loc, row).as_bytes());
        }
        index
    }

    /// Saving settings or collections also writes the index. Keep the
    /// original rows until the writer explicitly saves a repaired tree.
    pub(super) fn keep_original_rows(&mut self) {
        for it in self.items.values().filter(|i| i.memory_only && !i.toml.is_empty()) {
            if let Some(loc) = Arc::make_mut(&mut self.files).get_mut(&it.id) {
                loc.record = Some(format_record(&self.root, it, loc, it.toml.clone().into_table()).into());
            }
        }
    }

    pub(super) fn save_index(&self) {
        self.publish_files();
        self.queue.write_now(&self.root.join(MANIFEST), Folder::Existing, self.index_bytes());
    }

    pub(super) fn commit_tree(&self, mut op: Operation) {
        op.write(self.root.join(MANIFEST), Folder::Existing, Content::Bytes(Arc::new(self.index_bytes())));
        let mut current = self.live_files.write().unwrap_or_else(|e| e.into_inner());
        self.queue.run_op(op);
        *current = self.files.clone();
    }

    /// A chapter normally moves intact. Rename the directory itself so
    /// other files placed alongside the manuscript follow it too. Edits
    /// that also reshape the tree still need the individual steps below.
    fn move_intact_folder(&self, op: &mut Operation, changed: &commands::Touched, files: &Files) -> bool {
        let [(id, Some(_))] = changed.items.as_slice() else { return false };
        let (Some(from), Some(to)) = (self.files.get(id), files.get(id)) else { return false };
        if !cfg!(any(target_os = "linux", target_os = "macos", windows))
            || !op.is_empty()
            || !from.directory
            || !to.directory
            || from.path == to.path
            || self.files.len() != files.len()
            || self.has_unsaved_repairs()
        {
            return false;
        }
        let mut carried = Vec::new();
        for (key, old) in self.files.iter() {
            let Some(new) = files.get(key) else { return false };
            if old.directory != new.directory {
                return false;
            }
            if let Ok(rel) = old.path.strip_prefix(&from.path) {
                if new.path != to.path.join(rel) {
                    return false;
                }
                if old.directory && key != id {
                    carried.push((old.path.clone(), new.path.clone()));
                }
                if self.items[key].kind != ItemKind::Root {
                    carried.push((old.primary(), new.primary()));
                }
            } else if old.path != new.path {
                return false;
            }
        }
        op.move_directory(from.path.clone(), to.path.clone(), carried);
        true
    }

    pub(super) fn tree_steps(
        &mut self,
        op: &mut Operation,
        changed: &commands::Touched,
        texts: &[(ItemId, TextKind, Text)],
    ) {
        let mut files = layout(&self.root, &self.ordered_items(), &self.files, changed, Some(self));
        let now = Timestamp::now();
        for (id, _) in &changed.items {
            self.touched_items.insert(id.clone());
            op.involve(id.as_str());
            if let Some(loc) = files.get_mut(id) {
                loc.modified = Some(now);
            }
        }
        let mut bodies = HashSet::new();
        for (id, kind, text) in texts {
            self.touched_items.insert(id.clone());
            op.involve(id.as_str());
            let path = if *kind == TextKind::Body {
                bodies.insert(id);
                self.files.get(id).unwrap_or(&files[id]).primary()
            } else {
                self.content_path(id, *kind)
            };
            match text.content() {
                Content::Absent => op.remove(path),
                c if !self.files.contains_key(id) => op.create_file(path, c),
                c => op.write(path, Folder::Item { create: true }, c),
            }
        }
        let mut empty = Vec::new();
        let together = self.move_intact_folder(op, changed, &files);
        let previous: HashMap<_, _> = changed.items.iter().map(|(id, b)| (id, b)).collect();
        for (id, loc) in &mut files {
            let it = &self.items[id];
            if loc.record.is_none() {
                loc.record = Some(item_record(&self.root, it, loc).into());
            }
            if together {
                continue;
            }
            let old = self.files.get(id);
            let before = previous.get(id).and_then(|b| b.as_ref());
            let moved = old.is_some_and(|o| o.path != loc.path || o.directory != loc.directory);
            if old.is_some() && !moved && !previous.contains_key(id) {
                continue;
            }
            if loc.directory && (old.is_none() || moved) {
                op.make_dir(loc.path.clone());
            }
            if let Some(prev) = old.filter(|_| moved) {
                match (before.and_then(|b| b.image.as_ref()), &it.image) {
                    (Some(ImageRef::File(asset)), Some(ImageRef::Link(_))) => {
                        // Locate is undoable even if the original copy still exists.
                        op.move_file(prev.primary(), self.item_dir(id).join(asset.as_str()), MissingSource::Skip);
                    }
                    (Some(ImageRef::Link(_)), Some(ImageRef::File(asset))) => {
                        op.remove(prev.primary());
                        op.move_file(self.item_dir(id).join(asset.as_str()), loc.primary(), MissingSource::Skip);
                    }
                    _ if it.kind != ItemKind::Root => {
                        // A folder's optional body becomes a real file when
                        // it turns into a standalone document.
                        let missing = match it.kind {
                            ItemKind::Text if prev.directory => MissingSource::EmptyDocument,
                            ItemKind::Text => MissingSource::Required,
                            _ => MissingSource::Skip,
                        };
                        op.move_file(prev.primary(), loc.primary(), missing);
                    }
                    _ => {}
                }
                if prev.directory {
                    empty.push(prev.path.clone());
                }
            } else if old.is_none() && it.kind == ItemKind::Text && !bodies.contains(id) {
                create_file(op, loc.primary(), vec![]);
            }
            if (old.is_none() || before.is_some())
                && let Some(bytes) = shortcut(it)
                && before.and_then(shortcut).as_ref() != Some(&bytes)
            {
                if old.is_none() || moved && matches!(before.and_then(|b| b.image.as_ref()), Some(ImageRef::File(_))) {
                    create_file(op, loc.path.clone(), bytes);
                } else {
                    write(op, loc.path.clone(), bytes);
                }
            }
        }
        empty.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for dir in empty {
            op.remove_empty(dir);
        }
        for it in self.items.values_mut() {
            it.memory_only = false;
        }
        self.files = Arc::new(files);
        self.rebase_missing();
    }

    /// A chapter may be renamed in either Ruqoku or the file manager
    /// while some of its contents are still syncing. Follow parents first.
    fn rebase_missing(&mut self) {
        let mut ids: Vec<_> =
            self.missing.iter().map(|(id, (_, loc))| (loc.path.components().count(), id.clone())).collect();
        ids.sort_unstable_by_key(|(depth, _)| *depth);
        for (_, id) in ids {
            let (item, loc) = &self.missing[&id];
            let Some(parent) = item.parent.as_ref() else { continue };
            let Some(dir) = self.files.get(parent).or_else(|| self.missing.get(parent).map(|(_, l)| l)) else {
                continue;
            };
            if !dir.directory || loc.path.parent() == Some(&dir.path) {
                continue;
            }
            let path = dir.path.join(loc.path.file_name().unwrap());
            let seen = self.queue.fingerprints();
            if let Some(key) = seen.identity(&loc.path) {
                seen.identify(&path, key);
            }
            let (_, loc) = self.missing.get_mut(&id).unwrap();
            loc.path = path;
            loc.record = None;
        }
    }
}
