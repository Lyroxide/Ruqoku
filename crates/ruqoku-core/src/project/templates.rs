use super::*;
use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item as TItem, value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetDefault {
    #[default]
    Inherit,
    Off,
    Set(DocumentTarget),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TemplateDefault {
    #[default]
    Inherit,
    Set(String),
}

impl TemplateDefault {
    pub fn key(&self) -> Option<&str> {
        match self {
            Self::Inherit => None,
            Self::Set(key) => Some(key),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentDefaults {
    pub template: TemplateDefault,
    pub target: TargetDefault,
}

impl DocumentDefaults {
    pub(super) fn read(d: &DocumentMut) -> Self {
        let number = |k: &str| d.get(k)?.as_integer()?.try_into().ok();
        Self {
            template: match d.get("document_template").and_then(|v| v.as_str()) {
                None => TemplateDefault::Inherit,
                Some(key) => TemplateDefault::Set(key.into()),
            },
            target: match number("document_target") {
                None => TargetDefault::Inherit,
                Some(n) => {
                    DocumentTarget::new(n, number("document_limit")).map_or(TargetDefault::Off, TargetDefault::Set)
                }
            },
        }
    }

    pub(super) fn write(&self, d: &mut DocumentMut) {
        if let Some(key) = self.template.key() {
            d["document_template"] = value(key);
        } else {
            d.remove("document_template");
        }
        let (chars, max) = match self.target {
            TargetDefault::Inherit => (None, None),
            TargetDefault::Off => (Some(0), None),
            TargetDefault::Set(t) => (Some(t.chars()), t.max_chars()),
        };
        for (k, n) in [("document_target", chars), ("document_limit", max)] {
            if let Some(n) = n {
                d[k] = value(n as i64);
            } else {
                d.remove(k);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct DocumentTemplate {
    pub key: String,
    pub name: String,
    pub body: String,
    pub synopsis: String,
    pub notes: String,
    metadata: Item,
}

const BUILTINS: [(&str, &str, Option<&str>); 4] = [
    ("blank", "template.blank", None),
    ("character", "sheet.character", Some("sheet.character_body")),
    ("location", "sheet.location", Some("sheet.location_body")),
    ("beats", "sheet.beats", Some("sheet.beats_body")),
];

fn builtin(key: &str) -> bool {
    BUILTINS.iter().any(|b| b.0 == key)
}

impl DocumentTemplate {
    pub fn builtin(&self) -> bool {
        builtin(&self.key)
    }

    pub fn is_untouched_sheet(doc: &Document) -> bool {
        static SHEETS: std::sync::LazyLock<Vec<Document>> = std::sync::LazyLock::new(|| {
            BUILTINS.iter().filter_map(|b| b.2.map(|k| notation::read_document(&CONTENT_LANG.t(k)))).collect()
        });
        SHEETS.contains(doc)
    }

    pub fn preview(&self) -> String {
        let body = notation::read_document(&self.body).plain_text();
        [body.as_str(), &self.synopsis, &self.notes]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn target(&self) -> Option<DocumentTarget> {
        self.metadata.target
    }

    pub(super) fn apply(&self, it: &mut Item, target: TargetDefault) {
        let src = &self.metadata;
        it.target = match target {
            TargetDefault::Inherit => src.target,
            TargetDefault::Off => None,
            TargetDefault::Set(t) => Some(t),
        };
        it.label.clone_from(&src.label);
        it.icon.clone_from(&src.icon);
        it.status.clone_from(&src.status);
        it.keywords.clone_from(&src.keywords);
        it.custom.clone_from(&src.custom);
        it.indent_assist = src.indent_assist;
    }

    pub(super) fn texts(&self, id: &ItemId) -> Vec<(ItemId, TextKind, Text)> {
        let mut out = Vec::new();
        if !self.body.is_empty() {
            out.push((id.clone(), TextKind::Body, Text::Body(notation::read_document(&self.body))));
        }
        for (kind, text) in [(TextKind::Synopsis, &self.synopsis), (TextKind::Notes, &self.notes)] {
            if !text.is_empty() {
                out.push((id.clone(), kind, Text::Plain(text.clone())));
            }
        }
        out
    }
}

pub(super) fn write_templates(templates: &[DocumentTemplate], d: &mut DocumentMut) {
    let mut tables = ArrayOfTables::new();
    for t in templates {
        let mut row = t.metadata.to_document().into_table();
        row["title"] = value(&t.name);
        row["body"] = value(&t.body);
        row["synopsis"] = value(&t.synopsis);
        row["notes"] = value(&t.notes);
        tables.push(row);
    }
    if let Some(old) = d.get("document_templates").and_then(TItem::as_array_of_tables) {
        for row in unreadable_rows(old) {
            tables.push(row.clone());
        }
    } else if templates.is_empty() {
        return;
    }
    if tables.is_empty() {
        d.remove("document_templates");
    } else {
        d["document_templates"] = TItem::ArrayOfTables(tables);
    }
}

fn unreadable_rows(rows: &ArrayOfTables) -> impl Iterator<Item = &toml_edit::Table> {
    rows.iter().filter(|row| read_template(row).is_none())
}

fn read_template(row: &toml_edit::Table) -> Option<DocumentTemplate> {
    let string = |k: &str| row.get(k)?.as_str().map(str::to_owned);
    let key = string("id")?;
    if builtin(&key) {
        return None;
    }
    let mut metadata = Item::from_document(ItemId::parse(&key)?, DocumentMut::from(row.clone())).ok()?;
    if metadata.kind != ItemKind::Text {
        return None;
    }
    for k in ["body", "synopsis", "notes"] {
        metadata.toml.remove(k);
    }
    Some(DocumentTemplate {
        key,
        name: string("title")?,
        body: string("body")?,
        synopsis: string("synopsis")?,
        notes: string("notes")?,
        metadata,
    })
}

pub(super) fn read_templates(d: &DocumentMut) -> Vec<DocumentTemplate> {
    let mut keys = HashSet::new();
    d.get("document_templates")
        .and_then(TItem::as_array_of_tables)
        .into_iter()
        .flatten()
        .filter_map(read_template)
        .filter(|t| keys.insert(t.key.clone()))
        .collect()
}

impl Project {
    pub fn set_template_language(&mut self, lang: Lang) {
        self.lang = lang;
    }

    pub fn document_defaults(&self, parent: &ItemId) -> DocumentDefaults {
        let mut defaults = DocumentDefaults::default();
        for it in std::iter::once(parent).chain(self.ancestors(parent)).filter_map(|id| self.item(id)) {
            if matches!(it.kind, ItemKind::Root | ItemKind::Folder) {
                if defaults.template == TemplateDefault::Inherit {
                    defaults.template.clone_from(&it.defaults.template);
                }
                if defaults.target == TargetDefault::Inherit {
                    defaults.target = it.defaults.target;
                }
            }
            if defaults.template != TemplateDefault::Inherit && defaults.target != TargetDefault::Inherit {
                break;
            }
        }
        if defaults.template.key().is_some_and(|key| !self.has_template(key)) {
            defaults.template = TemplateDefault::Set("blank".into());
        }
        defaults
    }

    pub(super) fn has_template(&self, key: &str) -> bool {
        builtin(key) || self.manifest.templates.iter().any(|t| t.key == key)
    }

    pub fn document_templates(&self) -> Vec<DocumentTemplate> {
        BUILTINS
            .into_iter()
            .filter_map(|(k, ..)| self.document_template(k))
            .chain(self.manifest.templates.iter().cloned())
            .collect()
    }

    pub fn document_template(&self, key: &str) -> Option<DocumentTemplate> {
        let Some((_, label, content)) = BUILTINS.iter().find(|b| b.0 == key) else {
            let m = &self.manifest;
            let mut seed = m.templates.iter().find(|t| t.key == key)?.clone();
            let it = &mut seed.metadata;
            it.label = it.label.take().filter(|k| m.label(k).is_some());
            it.status = it.status.take().filter(|k| m.status(k).is_some());
            it.keywords.retain(|k| m.keyword(k).is_some());
            let valid: HashSet<_> =
                m.custom_fields.iter().filter(|f| it.custom_value(f).is_some()).map(|f| &f.id).collect();
            it.custom.retain(|k, _| valid.contains(k));
            return Some(seed);
        };
        let name = self.lang.t(label);
        let body = content.map(|key| CONTENT_LANG.t(key)).unwrap_or_default();
        Some(DocumentTemplate {
            key: key.into(),
            name,
            body,
            synopsis: String::new(),
            notes: String::new(),
            metadata: Item::new(ItemId::generate(), ItemKind::Text, "", None, "V".into()),
        })
    }

    pub fn capture_document(&self, id: &ItemId, body: &Document) -> Result<DocumentTemplate, StoreError> {
        let it = self.item(id).ok_or(StoreError::NoSuchItem)?;
        if !it.kind.has_text() || (it.kind == ItemKind::Folder && body.is_empty()) {
            return Err(StoreError::NotText);
        }
        let mut metadata = Item::new(ItemId::generate(), ItemKind::Text, "", None, "V".into());
        metadata.created = None;
        metadata.target = it.target;
        metadata.label.clone_from(&it.label);
        metadata.icon.clone_from(&it.icon);
        metadata.status.clone_from(&it.status);
        metadata.keywords.clone_from(&it.keywords);
        metadata.custom.clone_from(&it.custom);
        metadata.indent_assist = it.indent_assist;
        let plain = |kind| self.plain_file(id, kind).read().map_err(|_| StoreError::TextUnavailable);
        Ok(DocumentTemplate {
            key: metadata.id.to_string(),
            name: it.title.clone(),
            body: notation::write_document(body),
            synopsis: plain(TextKind::Synopsis)?,
            notes: plain(TextKind::Notes)?,
            metadata,
        })
    }

    pub fn save_document_template(
        &mut self,
        mut seed: DocumentTemplate,
        name: &str,
        replace: Option<&str>,
    ) -> Result<String, StoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        if Lang::ALL.iter().any(|lang| BUILTINS.iter().any(|b| lang.t(b.1) == name))
            || self.manifest.templates.iter().any(|t| t.name == name && Some(t.key.as_str()) != replace)
        {
            return Err(StoreError::NameTaken);
        }
        let idx = replace
            .map(|k| self.manifest.templates.iter().position(|t| t.key == k).ok_or(StoreError::UnknownValue))
            .transpose()?;
        seed.metadata.id = idx.map(|i| self.manifest.templates[i].metadata.id.clone()).unwrap_or_else(|| {
            let key = naming::key("template", name, self.manifest.templates.iter().map(|t| t.key.as_str()));
            ItemId::parse(&key).unwrap()
        });
        if let Some(i) = idx {
            seed.metadata.toml.clone_from(&self.manifest.templates[i].metadata.toml);
        }
        seed.key = seed.metadata.id.to_string();
        seed.metadata.created = None;
        seed.name = name.into();
        let key = seed.key.clone();
        self.update_manifest(|m| match idx {
            Some(i) => m.templates[i] = seed,
            None => m.templates.push(seed),
        });
        Ok(key)
    }

    pub fn delete_document_template(&mut self, key: &str) -> Result<(), StoreError> {
        if !self.manifest.templates.iter().any(|t| t.key == key) {
            return Err(StoreError::UnknownValue);
        }
        let users = self.items().filter(|it| it.defaults.template.key() == Some(key)).map(|it| it.id.clone()).collect();
        self.rewrite_items_and_manifest(
            users,
            "items",
            |it| it.defaults.template = TemplateDefault::Set("blank".into()),
            |m| m.templates.retain(|t| t.key != key),
        )
    }
}

#[derive(Clone, Debug)]
pub struct CaptureOptions {
    pub folders: bool,
    pub defaults: bool,
    pub schema: bool,
    pub settings: bool,
    pub collections: bool,
    pub titles: bool,
    pub contents: HashSet<ItemId>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            folders: true,
            defaults: true,
            schema: true,
            settings: true,
            collections: true,
            titles: false,
            contents: HashSet::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Entry {
    id: String,
    item: String,
    body: String,
    synopsis: String,
    notes: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectBlueprint {
    version: u32,
    pub name: String,
    pub description: String,
    manifest: String,
    collections: String,
    entries: Vec<Entry>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid project template")
}

fn remap_rules(collections: &mut CollectionsFile, ids: &HashMap<ItemId, ItemId>) {
    collections.collections.retain_mut(|c| {
        let CollectionKind::Rules { rules, .. } = &mut c.kind else { return false };
        for rule in rules {
            if let Rule::Location { container, .. } | Rule::Names { page: container } = rule {
                let Some(new) = ids.get(container) else { return false };
                *container = new.clone();
            }
        }
        true
    });
}

// Arrows may point at later siblings. Both capture and creation need the
// complete ID map before copying a board, unlike the parent-first tree.
fn remap_card_boards(item: &mut Item, ids: &HashMap<ItemId, ItemId>, collections: &CollectionsFile) {
    item.card_boards = std::mem::take(&mut item.card_boards)
        .into_iter()
        .filter_map(|(key, mut board)| {
            let key = if let Some(id) = key.strip_prefix("collection:user:") {
                if !collections.collections.iter().any(|c| c.id == id) {
                    return None;
                }
                key
            } else {
                ids.get(&ItemId::parse(&key)?)?.to_string()
            };
            board.links.retain_mut(|link| {
                let Some(to) = ids.get(&link.to) else { return false };
                link.to = to.clone();
                true
            });
            (!board.is_empty()).then_some((key, board))
        })
        .collect();
}

impl Project {
    pub fn capture_project(
        &self,
        name: &str,
        description: &str,
        options: &CaptureOptions,
        open: &HashMap<ItemId, Document>,
    ) -> Result<ProjectBlueprint, StoreError> {
        if name.trim().is_empty() {
            return Err(StoreError::EmptyName);
        }
        let src = self.manifest();
        let mut ids: HashMap<ItemId, ItemId> = HashMap::new();
        let mut captured = vec![];
        let mut selected = HashSet::new();
        for id in &options.contents {
            selected.extend(self.subtree(id));
        }
        for (position, root) in self.roots().into_iter().enumerate() {
            for id in self.subtree(&root) {
                let Some(it) = self.item(&id) else { continue };
                let content = selected.contains(&id) && !self.in_trash(&id);
                match it.kind {
                    ItemKind::Root => (),
                    ItemKind::Folder if options.folders || content => (),
                    ItemKind::Text if options.titles || content => (),
                    _ => continue,
                }
                if it.kind != ItemKind::Root && self.in_trash(&id) {
                    continue;
                }
                let parent = self.ancestors(&id).find_map(|p| ids.get(p).cloned());
                let slot = ItemId::parse(&format!("slot-{}", ids.len() + 1)).unwrap();
                let mut clean = Item::new(slot, it.kind, &it.title, parent, it.order.clone());
                ids.insert(id.clone(), clean.id.clone());
                clean.root_position = (it.kind == ItemKind::Root).then_some(position);
                clean.root_role = it.root_role;
                clean.portraits = it.portraits;
                clean.icon.clone_from(&it.icon);
                clean.recognise_names = it.recognise_names;
                clean.include_in_export = it.include_in_export;
                clean.indent_assist = it.indent_assist;
                if options.defaults {
                    clean.defaults.clone_from(&it.defaults);
                }
                if options.settings {
                    clean.target = it.target;
                }
                let (mut body, mut synopsis, mut notes) = Default::default();
                if content {
                    clean.card_boards.clone_from(&it.card_boards);
                    if it.kind.has_text() {
                        let doc = match open.get(&id) {
                            Some(doc) => doc.clone(),
                            None => {
                                let data = self.body_file(&id).read().map_err(|_| StoreError::TextUnavailable)?;
                                if data.invalid_utf8 {
                                    return Err(StoreError::TextUnavailable);
                                }
                                data.doc
                            }
                        };
                        body = notation::write_document(&doc);
                    }
                    let read = |k| self.plain_file(&id, k).read().map_err(|_| StoreError::TextUnavailable);
                    synopsis = read(TextKind::Synopsis)?;
                    notes = read(TextKind::Notes)?;
                    clean.names.clone_from(&it.names);
                    if options.schema {
                        clean.label.clone_from(&it.label);
                        clean.status.clone_from(&it.status);
                        clean.keywords.clone_from(&it.keywords);
                        clean.custom.clone_from(&it.custom);
                    }
                }
                captured.push((clean, body, synopsis, notes));
            }
        }
        let mut m = Manifest::new(
            "",
            if options.settings { src.default_mode } else { WritingMode::Vertical },
            [ids[&src.manuscript].clone(), ids[&src.research].clone(), ids[&src.trash].clone()],
            self.lang,
        );
        if options.settings {
            m.editor.clone_from(&src.editor);
            // Personal templates don't include the project's image files.
            if matches!(m.editor.backdrop, Some(crate::focus::Backdrop::Image { .. })) {
                m.editor.backdrop = None;
            }
            m.targets = src.targets.clone();
            m.targets.deadline = None;
            m.assists.clone_from(&src.assists);
            m.use_app_assists = src.use_app_assists;
            m.name_ruby = src.name_ruby;
            m.keep_explicit_marks = src.keep_explicit_marks;
            m.narou_emphasis = src.narou_emphasis;
            m.separator_blank_lines = src.separator_blank_lines;
            m.separator_line.clone_from(&src.separator_line);
        }
        if options.schema {
            m.labels.clone_from(&src.labels);
            m.label_title.clone_from(&src.label_title);
            m.statuses.clone_from(&src.statuses);
            m.status_title.clone_from(&src.status_title);
            m.keywords.clone_from(&src.keywords);
            m.custom_fields.clone_from(&src.custom_fields);
        }
        if options.defaults {
            m.templates.clone_from(&src.templates);
            for t in &mut m.templates {
                t.metadata.toml = DocumentMut::new();
            }
            if !options.schema {
                for t in &mut m.templates {
                    t.metadata.label = None;
                    t.metadata.status = None;
                    t.metadata.keywords.clear();
                    t.metadata.custom.clear();
                }
            }
        }
        let mut cf = CollectionsFile::new(if options.collections && options.schema {
            self.collections().to_vec()
        } else {
            vec![]
        });
        remap_rules(&mut cf, &ids);
        let entries = captured.into_iter().map(|(mut item, body, synopsis, notes)| {
            remap_card_boards(&mut item, &ids, &cf);
            Entry { id: item.id.to_string(), item: item.to_toml(), body, synopsis, notes }
        }).collect();
        Ok(ProjectBlueprint {
            version: 1,
            name: name.trim().into(),
            description: description.into(),
            manifest: m.to_toml(),
            entries,
            collections: cf.to_toml(),
        })
    }
}

#[derive(Default)]
pub struct TemplateLibrary {
    pub entries: Vec<(ItemId, ProjectBlueprint)>,
    pub incomplete: bool,
}

impl ProjectBlueprint {
    pub fn library() -> PathBuf {
        crate::settings::paths::config_dir().join("project-templates")
    }

    pub fn list(dir: &Path) -> TemplateLibrary {
        let mut result = TemplateLibrary::default();
        let files = match fs::read_dir(dir) {
            Ok(files) => files,
            Err(e) => {
                result.incomplete = e.kind() != io::ErrorKind::NotFound;
                return result;
            }
        };
        for file in files {
            match file.and_then(Self::read_entry) {
                Ok(Some(entry)) => result.entries.push(entry),
                Ok(None) => (),
                Err(_) => result.incomplete = true,
            }
        }
        result.entries.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        result
    }

    fn read_entry(file: fs::DirEntry) -> io::Result<Option<(ItemId, Self)>> {
        let path = file.path();
        if !file.file_type()?.is_file() || path.extension().and_then(|s| s.to_str()) != Some("toml") {
            return Ok(None);
        }
        let id = path.file_stem().and_then(|s| s.to_str()).and_then(ItemId::parse).ok_or_else(invalid)?;
        let data: Self = toml::from_str(&fs::read_to_string(path)?).map_err(|_| invalid())?;
        if data.version != 1 || data.name.trim().is_empty() || data.mode(Lang::En).is_none() {
            return Err(invalid());
        }
        Ok(Some((id, data)))
    }

    pub fn save(&self, dir: &Path, replace: Option<&ItemId>) -> io::Result<ItemId> {
        if self.name.trim().is_empty() {
            return Err(invalid());
        }
        if Self::list(dir).entries.iter().any(|(k, b)| Some(k) != replace && b.name == self.name) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let id = replace.cloned().unwrap_or_else(|| {
            let mut names = naming::Names::default();
            let name = names
                .file(&naming::stem(&self.name, "Template"), "", |n| naming::occupied(&dir.join(format!("{n}.toml"))));
            ItemId::parse(&name).unwrap()
        });
        fsx::create_dir_durable(dir)?;
        fsx::write_atomic(
            &dir.join(format!("{id}.toml")),
            toml::to_string(self).map_err(io::Error::other)?.as_bytes(),
        )?;
        Ok(id)
    }

    pub fn delete(dir: &Path, id: &ItemId) -> io::Result<()> {
        fs::remove_file(dir.join(format!("{id}.toml")))
    }

    pub fn mode(&self, lang: Lang) -> Option<WritingMode> {
        Manifest::from_toml(&self.manifest, lang).ok().map(|m| m.default_mode)
    }

    pub fn create(&self, parent: &Path, title: &str, mode: WritingMode, lang: Lang) -> Result<PathBuf, CreateError> {
        if self.version != 1 {
            return Err(invalid().into());
        }
        let mut m = Manifest::from_toml(&self.manifest, lang).map_err(|_| invalid())?;
        let mut cf = CollectionsFile::from_toml(&self.collections).map_err(|_| invalid())?;
        let mut ids: HashMap<ItemId, ItemId> = HashMap::new();
        let mut items = vec![];
        let keys_in_capture_order = order::spread(self.entries.len());
        for (e, order) in self.entries.iter().zip(keys_in_capture_order) {
            let id = ItemId::parse(&e.id).ok_or_else(invalid)?;
            let mut it = Item::from_toml(id.clone(), &e.item).map_err(|_| invalid())?;
            if !it.kind.can_have_children() || (it.kind == ItemKind::Root) != it.parent.is_none() {
                return Err(invalid().into());
            }
            if let Some(p) = &it.parent {
                it.parent = Some(ids.get(p).cloned().ok_or_else(invalid)?);
            }
            it.id = ItemId::numbered(it.kind, ids.len() as u64 + 1);
            it.order = order;
            it.created = Some(Timestamp::now());
            if ids.insert(id, it.id.clone()).is_some() {
                return Err(invalid().into());
            }
            items.push(it);
        }
        for root in [&mut m.manuscript, &mut m.research, &mut m.trash] {
            *root = ids.get(root).cloned().ok_or_else(invalid)?;
        }
        m.id = naming::project_id(title);
        m.targets.deadline = None;
        m.created = Some(Timestamp::here());
        m.title = title.into();
        m.default_mode = mode;
        remap_rules(&mut cf, &ids);
        for item in &mut items {
            remap_card_boards(item, &ids, &cf);
        }
        let dir = parent.join(naming::stem(title, "Project"));
        if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
            return Err(CreateError::NotEmpty);
        }
        let mut texts = vec![];
        for (item, e) in items.iter().zip(&self.entries) {
            for (kind, s) in TextKind::ALL.into_iter().zip([&e.body, &e.synopsis, &e.notes]) {
                texts.push((item.id.clone(), kind, s.as_str()));
            }
        }
        storage::create(&dir, &m, &cf, &items, &texts)?;
        Ok(dir)
    }
}
