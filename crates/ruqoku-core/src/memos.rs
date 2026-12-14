//! Memos stay in notes.txt. A plain pre-existing note is one memo, with
//! paragraphs intact. Only our own relative picture links are attachments.
use crate::project::AssetName;

pub const SEPARATOR: &str = "\n\n<!-- memo -->\n\n";
const LINK: &str = "\n![](../../memo-images/";

pub struct Memo<'a> {
    pub text: &'a str,
    pub images: Vec<AssetName>,
}

pub fn first_text(notes: &str) -> &str {
    let first = notes.split_once(SEPARATOR).map_or(notes, |(first, _)| first);
    parse(first).text
}

pub fn first_image(notes: &str) -> Option<AssetName> {
    notes.split(SEPARATOR).find_map(|part| parse(part).images.into_iter().next())
}

pub fn parse(mut part: &str) -> Memo<'_> {
    let mut images = Vec::new();
    while let Some((text, tail)) = part.rsplit_once(LINK) {
        let Some(name) = tail.strip_suffix(')').and_then(AssetName::parse) else { break };
        let Some((hash, ext)) = name.as_str().split_once('.') else { break };
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !matches!(ext, "png" | "jpg" | "gif" | "webp" | "bmp" | "svg")
        {
            break;
        }
        images.push(name);
        part = text;
    }
    images.reverse();
    Memo { text: part, images }
}

pub fn encode(text: &str, images: &[AssetName]) -> String {
    let mut out = text.to_owned();
    for image in images {
        out.push_str(LINK);
        out.push_str(image.as_str());
        out.push(')');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_and_attachments_round_trip_without_interpreting_other_links() {
        let text = "古いメモ\n\n![](../../memo-images/../not-a-picture)";
        let images = ["png", "jpg"].map(|ext| AssetName::parse(&format!("{}.{ext}", "a".repeat(64))).unwrap());
        let encoded = encode(text, &images);
        let memo = parse(&encoded);
        assert_eq!(memo.text, text);
        assert_eq!(memo.images, images);
        assert_eq!(first_image(&format!("bio{SEPARATOR}{encoded}")), Some(images[0].clone()));
        assert_eq!(first_image(text), None);
        assert_eq!(parse(text).text, text);
    }
}
