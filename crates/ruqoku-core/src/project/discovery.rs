//! Reconcile files added or moved by another editor. A path is sufficient
//! for ordinary edits. Machine-local file numbers let a rename keep the same
//! project key without embedding IDs in the writer's text.
use super::storage::{FOLDER_BODY, Files, Location};
use super::*;

const CACHE: &str = ".ruqoku/files.json";

struct Entry {
    path: PathBuf,
    directory: bool,
    identity: fsx::Identity,
    prior: Option<ItemId>,
}

fn kind_of(path: &Path) -> Option<ItemKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "txt" => Some(ItemKind::Text),
        "pdf" => Some(ItemKind::Pdf),
        "url" => Some(ItemKind::Webpage),
        "link" => Some(ItemKind::Image),
        _ => storage::image_extension(path).map(|_| ItemKind::Image),
    }
}

#[derive(Default)]
pub(super) struct Disk {
    entries: Vec<Entry>,
    protected: Vec<PathBuf>,
    skipped: Vec<Repair>,
    temps: Vec<PathBuf>,
    retry: bool,
}

impl Disk {
    fn inaccessible(&mut self, path: PathBuf, e: io::Error) {
        if e.kind() == io::ErrorKind::NotFound {
            self.retry = true;
        } else {
            let item = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.skipped.push(Repair { item, kind: RepairKind::UnreadableEntry });
            tracing::warn!(error = %e, path = %path.display(), "could not inspect project entry");
        }
        self.protected.push(path);
    }

    pub fn read(root: &Path, files: &Files, seen: &Fingerprints) -> io::Result<Disk> {
        let mut disk = Disk::default();
        let mut identities = HashMap::new();
        let mut known = HashMap::new();
        for (id, file) in files {
            known.insert(file.path.as_path(), id);
            if let Some(identity) = seen.identity(&file.path) {
                identities.entry(identity).and_modify(|old| *old = None).or_insert(Some(id));
            }
        }
        // A copy made by another system may spell the names another way.
        let mut spellings = None;
        let mut dirs = vec![root.to_owned()];
        let mut used = HashSet::new();
        let mut useful = HashSet::new();
        while let Some(dir) = dirs.pop() {
            let listing =
                fs::read_dir(&dir).and_then(|rd| rd.map(|e| e.map(|e| e.path())).collect::<io::Result<Vec<_>>>());
            let mut paths = match listing {
                Ok(paths) => paths,
                Err(e) if dir == root => return Err(e),
                Err(e) => {
                    disk.inaccessible(dir, e);
                    continue;
                }
            };
            if paths.is_empty() {
                useful.insert(dir.clone());
            }
            // On a case-sensitive volume a second "chapter.txt" must not
            // take the indexed "Chapter.txt" file's place or its notes.
            paths.sort_by(|a, b| known.contains_key(b.as_path()).cmp(&known.contains_key(a.as_path())).then(a.cmp(b)));
            let mut siblings = HashSet::new();
            for path in paths {
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
                if name.starts_with('.') || dir == root && name == MANIFEST {
                    if fsx::write_temp(name) {
                        disk.temps.push(path);
                    }
                    continue;
                }
                if fsx::is_redirection(&path) {
                    if dir != root || known.contains_key(path.as_path()) {
                        disk.protected.push(path.clone());
                        disk.skipped.push(Repair { item: name.to_string(), kind: RepairKind::Redirection });
                    }
                    continue;
                }
                let meta = match fs::symlink_metadata(&path) {
                    Ok(meta) => meta,
                    Err(e) => {
                        disk.inaccessible(path, e);
                        continue;
                    }
                };
                let directory = meta.is_dir();
                let identity = fsx::identity(&path, &meta);
                let exact = known.get(path.as_path()).copied();
                let hint = identities.get(&identity).copied().flatten().filter(|id| {
                    let old = &files[*id].path;
                    !naming::occupied(old)
                        || naming::folded(&old.to_string_lossy()) == naming::folded(&path.to_string_lossy())
                });
                let respelled = || {
                    let spellings = spellings.get_or_insert_with(|| {
                        let mut names = HashMap::new();
                        for (id, file) in files {
                            let name = naming::folded(&file.path.to_string_lossy());
                            names.entry(name).and_modify(|old| *old = None).or_insert(Some(id));
                        }
                        names
                    });
                    let id = spellings.get(&naming::folded(&path.to_string_lossy())).copied().flatten()?;
                    // Where both spellings open the same file, the old one
                    // still finds it.
                    let old = &files[id].path;
                    let free = fs::symlink_metadata(old).map_or(true, |meta| fsx::identity(old, &meta) == identity);
                    free.then_some(id)
                };
                let prior = exact.or(hint).or_else(respelled).filter(|id| {
                    let old = &files[*id];
                    old.directory == directory
                        && !used.contains(*id)
                        && (dir == root) == (old.path.parent() == Some(root))
                        && (directory || kind_of(&old.path) == kind_of(&path))
                });
                if exact.is_some() && prior.is_none() {
                    disk.protected.push(path);
                    continue;
                }
                if dir == root {
                    // Do not take ownership of unrelated directories (exports,
                    // repository tools, etc.) alongside the project's roots.
                    if !directory || prior.is_none() {
                        continue;
                    }
                } else if !directory {
                    if !meta.is_file()
                        || (prior.is_none()
                            && !matches!(kind_of(&path), Some(ItemKind::Text | ItemKind::Pdf))
                            && storage::image_extension(&path).is_none())
                    {
                        continue;
                    }
                    if dir.parent() != Some(root) && naming::folded(name) == naming::folded(FOLDER_BODY) {
                        useful.insert(dir.clone());
                        continue;
                    }
                }
                if !naming::portable(name) || !siblings.insert(naming::folded(name)) {
                    disk.skipped.push(Repair { item: name.to_string(), kind: RepairKind::InvalidName });
                    disk.protected.push(path);
                    continue;
                }
                if directory {
                    dirs.push(path.clone());
                }
                if let Some(id) = prior {
                    used.insert(id.clone());
                }
                disk.entries.push(Entry { path, directory, identity, prior: prior.cloned() });
            }
        }
        // Keep genuinely new empty folders. Do not import a vacated
        // directory again just because it still contains .DS_Store or
        // other files which have never belonged to the tree.
        for entry in disk.entries.iter().rev() {
            if !entry.directory || entry.prior.is_some() || useful.contains(&entry.path) {
                useful.insert(fsx::parent_dir(&entry.path).to_owned());
            }
        }
        disk.entries.retain(|e| !e.directory || e.prior.is_some() || useful.contains(&e.path));
        Ok(disk)
    }

    pub(super) fn moved<'a>(&'a self, files: &'a Files) -> impl Iterator<Item = (&'a ItemId, &'a Location, &'a Path)> {
        self.entries.iter().filter_map(|entry| {
            let id = entry.prior.as_ref()?;
            let old = files.get(id)?;
            (old.path != entry.path).then_some((id, old, entry.path.as_path()))
        })
    }
}

impl Project {
    pub(super) fn discover_on_open(&mut self) -> Result<(), OpenError> {
        let seen = self.queue.fingerprints();
        let files = storage::scan_files(&self.files, &self.missing);
        let cache = self.root.join(CACHE);
        if !fsx::redirected_in(&self.root, &cache)
            && let Ok((bytes, _)) = fsx::read_with_meta(&cache)
            && let Ok(keys) = serde_json::from_slice::<HashMap<ItemId, fsx::Identity>>(&bytes)
        {
            for (id, key) in keys {
                if let Some(loc) = files.get(&id) {
                    seen.identify(&loc.path, key);
                }
            }
        }
        let disk = Disk::read(&self.root, &files, seen)?;
        for path in &disk.temps {
            if !fsx::redirected_in(&self.root, path) && path.is_file() {
                let _ = fs::remove_file(path);
            }
        }
        // A checkout can legitimately lack empty folders. Restore them only
        // after matching external moves, never before looking for the files.
        let present: HashSet<_> = disk.entries.iter().filter_map(|e| e.prior.as_ref()).collect();
        for (id, loc) in self.files.iter() {
            if !loc.directory
                || present.contains(id)
                || self.items[id].memory_only
                || disk.protected.iter().any(|dir| loc.path.starts_with(dir))
            {
                continue;
            }
            let path = &loc.path;
            if self.items[id].kind != ItemKind::Root && seen.identity(path).is_some() {
                continue;
            }
            if !fsx::redirected_in(&self.root, path)
                && !naming::occupied(path)
                && !disk.moved(&self.files).any(|(_, old, _)| path.starts_with(&old.path))
            {
                fsx::create_dir_durable(path)?;
                seen.identify(path, fsx::identity(path, &fs::symlink_metadata(path)?));
            }
        }
        self.reconcile(disk, &mut Rescan::default());
        self.remember_files();
        Ok(())
    }

    pub(super) fn remember_files(&self) {
        if self._lock.is_none() {
            return;
        }
        let cache = self.root.join(CACHE);
        if fsx::redirected_in(&self.root, &cache) {
            return;
        }
        let seen = self.queue.fingerprints();
        let files = storage::scan_files(&self.files, &self.missing);
        let keys: std::collections::BTreeMap<_, _> =
            files.iter().filter_map(|(id, loc)| seen.identity(&loc.path).map(|key| (id.as_str(), key))).collect();
        let Ok(bytes) = serde_json::to_vec(&keys) else { return };
        match fsx::read_with_meta(&cache) {
            Ok((old, _)) if old == bytes => return,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return,
            _ => {}
        }
        let _ = fsx::write_atomic(&cache, &bytes);
    }

    pub(super) fn reconcile(&mut self, disk: Disk, out: &mut Rescan) {
        out.retry |= disk.retry;
        // Do not partially reparent a subtree while a write or a conflict
        // still belongs to one of its previous paths.
        if disk.moved(&self.files).any(|(_, old, _)| self.queue.is_pending(&old.primary())) {
            out.retry = true;
            return;
        }
        for r in disk.skipped {
            self.repaired(r);
        }
        if self.has_unsaved_repairs() {
            return;
        }
        let seen = self.queue.fingerprints().clone();
        let mut missing: HashSet<_> = self.files.keys().cloned().collect();
        let mut by_dir = HashMap::<PathBuf, ItemId>::new();
        let mut changed = false;
        let mut manuscript = HashSet::new();
        let mut additions = HashMap::<ItemId, Vec<Item>>::new();
        let mut misplaced = false;
        for Entry { path, directory, identity, prior } in disk.entries {
            let parent = path.parent().and_then(|p| by_dir.get(p)).cloned();
            if parent.is_none() && path.parent() != Some(&self.root) {
                continue;
            }
            let under_manuscript = parent.as_ref().is_some_and(|id| manuscript.contains(id));
            if !directory && under_manuscript && kind_of(&path) != Some(ItemKind::Text) {
                if prior.is_none() {
                    continue;
                }
                misplaced = true;
            }
            let name = if directory { path.file_name() } else { path.file_stem() }.unwrap();
            let name = naming::title(&name.to_string_lossy());
            let id = if let Some(id) = prior {
                missing.remove(&id);
                if let Some((item, loc)) = self.missing.remove(&id) {
                    self.items.insert(id.clone(), item);
                    Arc::make_mut(&mut self.files).insert(id.clone(), loc);
                    changed = true;
                }
                let Some(loc) = self.files.get(&id) else { continue };
                if loc.path != path || self.items[&id].parent != parent {
                    let loc = Arc::make_mut(&mut self.files).get_mut(&id).unwrap();
                    let it = self.items.get_mut(&id).unwrap();
                    let old = loc.primary();
                    let file = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if !naming::same_spelling(&file(&loc.path), &file(&path)) {
                        it.title = name;
                    }
                    it.parent = parent;
                    if under_manuscript && it.kind.is_reference() {
                        it.toml = it.to_document();
                    }
                    loc.path = path.clone();
                    loc.record = None;
                    loc.modified = Some(Timestamp::now());
                    if it.kind != ItemKind::Root && old != loc.primary() {
                        seen.moved(&old, &loc.primary());
                    }
                    changed = true;
                }
                id
            } else {
                let Some(parent) = parent else { continue };
                let kind = if directory { ItemKind::Folder } else { kind_of(&path).unwrap() };
                let id = self.allocate_id(kind);
                let mut it = Item::new(id.clone(), kind, &name, Some(parent.clone()), String::new());
                if kind == ItemKind::Image {
                    it.image = storage::copied_image(&path);
                }
                it.memory_only = false;
                let loc = Location { path: path.clone(), directory, modified: modified(&path), record: None };
                Arc::make_mut(&mut self.files).insert(id.clone(), loc);
                additions.entry(parent).or_default().push(it);
                changed = true;
                id
            };
            seen.identify(&path, identity);
            if under_manuscript || id == self.manifest.manuscript {
                manuscript.insert(id.clone());
            }
            if directory {
                by_dir.insert(path, id);
            }
        }
        // Never interpret a missing root, an unreadable subtree or a pending
        // write as a request to delete everything beneath it.
        let mut protected = disk.protected;
        for id in &missing {
            if self.items[id].kind == ItemKind::Root
                || self.queue.is_pending(&self.files[id].primary())
                || self.files[id].directory && naming::occupied(&self.files[id].path)
            {
                protected.push(self.files[id].path.clone());
            }
        }
        for id in missing {
            let loc = &self.files[&id];
            if protected.iter().any(|p| loc.path.starts_with(p) || p.starts_with(&loc.path)) {
                continue;
            }
            if self.items[&id].kind.is_reference()
                && self.items[&id]
                    .parent
                    .as_ref()
                    .is_some_and(|p| self.files.get(p).is_some_and(|loc| by_dir.contains_key(&loc.path)))
            {
                continue;
            }
            let loc = Arc::make_mut(&mut self.files).remove(&id).unwrap();
            let item = self.items.remove(&id).unwrap();
            self.missing.insert(id.clone(), (item, loc));
            out.removed.push(id);
            changed = true;
        }
        if changed {
            self.rebuild_children();
            for (parent, items) in additions {
                self.append_discovered(parent, items);
            }
            self.revision += 1;
            out.tree = true;
            self.write_changed(Operation::journaled(&self.root, "external_tree"), &commands::Touched::default(), &[]);
            if misplaced {
                self.recover_invalid_items();
                self.rebuild_children();
                self.fill_missing_paths();
                self.publish_files();
            }
        }
    }

    fn append_discovered(&mut self, parent: ItemId, items: Vec<Item>) {
        let siblings = self.children.entry(parent).or_default();
        let last = siblings.last().map(|id| self.items[id].order.as_str());
        let keys = order::between_many(last, None, items.len()).unwrap_or_else(|| {
            let mut keys = order::spread(siblings.len() + items.len());
            let new = keys.split_off(siblings.len());
            for (id, key) in siblings.iter().zip(keys) {
                self.items.get_mut(id).unwrap().order = key;
                Arc::make_mut(&mut self.files).get_mut(id).unwrap().record = None;
            }
            new
        });
        for (mut item, key) in items.into_iter().zip(keys) {
            item.order = key;
            siblings.push(item.id.clone());
            self.items.insert(item.id.clone(), item);
        }
    }
}
