use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::i18n::Lang;
use crate::project::{CustomFieldKind, Item, Manifest};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CardField {
    Label,
    Keywords,
    Status,
    Count,
    Custom(String),
}

impl CardField {
    pub const BUILTINS: [Self; 4] = [Self::Label, Self::Keywords, Self::Status, Self::Count];

    fn name(&self) -> &'static str {
        match self {
            Self::Label => "label",
            Self::Keywords => "keywords",
            Self::Status => "status",
            Self::Count => "count",
            Self::Custom(_) => "",
        }
    }
}

impl Serialize for CardField {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Custom(id) => s.collect_str(&format_args!("custom:{id}")),
            _ => s.serialize_str(self.name()),
        }
    }
}

/// Fields shared by all Cards panes of a project. An empty set is intentional.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CardFace(BTreeSet<CardField>);

impl Default for CardFace {
    fn default() -> Self {
        Self(CardField::BUILTINS.into())
    }
}

impl<'de> Deserialize<'de> for CardFace {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(d)?;
        let fields = names.into_iter().filter_map(|name| {
            if let Some(id) = name.strip_prefix("custom:").filter(|s| !s.is_empty()) {
                return Some(CardField::Custom(id.to_owned()));
            }
            CardField::BUILTINS.into_iter().find(|f| f.name() == name)
        });
        Ok(Self(fields.collect()))
    }
}

impl CardFace {
    pub fn shows(&self, field: &CardField) -> bool {
        self.0.contains(field)
    }

    pub fn toggle(&mut self, field: CardField) {
        if !self.0.remove(&field) {
            self.0.insert(field);
        }
    }

    pub fn prune(&mut self, manifest: &Manifest) -> bool {
        let before = self.0.len();
        self.0.retain(|f| !matches!(f, CardField::Custom(id) if manifest.custom_field(id).is_none()));
        self.0.len() != before
    }

    pub fn custom_line(&self, item: &Item, manifest: &Manifest, lang: Lang) -> Option<String> {
        if item.custom.is_empty() || !self.0.iter().any(|f| matches!(f, CardField::Custom(_))) {
            return None;
        }
        let mut parts = Vec::new();
        for field in &manifest.custom_fields {
            if self.shows(&CardField::Custom(field.id.clone()))
                && let Some(value) = item.custom_value_text(field)
            {
                parts.push(if matches!(field.kind, CustomFieldKind::Checkbox) {
                    value
                } else {
                    lang.t_args("cards.field_value", &[("field", &field.name), ("value", &value)])
                });
            }
        }
        (!parts.is_empty()).then(|| parts.join(&lang.t("common.list_sep")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{CustomFieldType, CustomValue, ItemKind, MetaChange, Place, Project, Template, WritingMode};

    #[test]
    fn face_follows_project_field_order_and_displays_choice_names() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let item = p.create_item(ItemKind::Text, "Scene", Place::LastIn(p.manifest().manuscript.clone())).unwrap();
        let pov = p.add_custom_field("POV", CustomFieldType::Choice).unwrap();
        let option = p.add_choice_option(&pov, "Mio", None).unwrap();
        let place = p.add_custom_field("Location", CustomFieldType::Text).unwrap();
        for (field, value) in [
            (pov.clone(), CustomValue::Choice(option)),
            (place.clone(), CustomValue::Text("Tokyo".into())),
        ] {
            p.set_meta(std::slice::from_ref(&item), MetaChange::Custom { field, value: Some(value) }).unwrap();
        }
        let mut face = CardFace::default();
        assert_eq!(face.custom_line(p.item(&item).unwrap(), p.manifest(), Lang::En), None);
        face.toggle(CardField::Custom(place));
        face.toggle(CardField::Custom(pov.clone()));
        assert_eq!(face.custom_line(p.item(&item).unwrap(), p.manifest(), Lang::En).unwrap(), "POV: Mio, Location: Tokyo");
        p.remove_custom_field(&pov).unwrap();
        assert!(face.prune(p.manifest()));
        assert!(!face.shows(&CardField::Custom(pov)));
        assert_eq!(face.custom_line(p.item(&item).unwrap(), p.manifest(), Lang::En).unwrap(), "Location: Tokyo");
    }
}
