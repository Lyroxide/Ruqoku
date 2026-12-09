//! A page's bytes as text (RS-10): the encoding is taken from a byte-order
//! mark, then the HTTP charset, then the page's own declaration, and is
//! guessed from the bytes only when none of them names one.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};

/// How far into a page its `<meta>` declaration is looked for. The HTML
/// standard's prescan stops at 1024 bytes, but browsers decode the page
/// again when the parser meets a later declaration, and older Japanese
/// sites put one after long comments, so the head is read further.
const PRESCAN: usize = 64 * 1024;
/// How much of a page the guess reads.
const GUESS: usize = 1024 * 1024;

/// Decodes a page fetched from `host` whose `Content-Type` was
/// `content_type`. UTF-8, Shift_JIS, EUC-JP and ISO-2022-JP are among the
/// encodings told apart when nothing names one; Japanese is assumed more
/// likely for a host under `.jp`. Bytes that are not valid in the encoding
/// become U+FFFD.
pub fn decode(bytes: &[u8], content_type: Option<&str>, host: Option<&str>) -> String {
    let named =
        content_type.and_then(charset_param).and_then(|l| Encoding::for_label(l.as_bytes())).or_else(|| prescan(bytes));
    let encoding = named.unwrap_or_else(|| guess(bytes, host));
    // `decode` lets a byte-order mark override the encoding, as it must.
    encoding.decode(bytes).0.into_owned()
}

fn guess(bytes: &[u8], host: Option<&str>) -> &'static Encoding {
    // ISO-2022-JP is guessed too: a saved page never runs scripts (SP-2),
    // so the escape sequences browsers fear cannot reach any.
    let mut d = EncodingDetector::new(Iso2022JpDetection::Allow);
    d.feed(&bytes[..bytes.len().min(GUESS)], true);
    let jp = host.is_some_and(|h| h.to_ascii_lowercase().trim_end_matches('.').ends_with(".jp"));
    d.guess(jp.then_some(b"jp".as_slice()), Utf8Detection::Allow)
}

/// The `charset` parameter of a `Content-Type` value.
fn charset_param(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim().eq_ignore_ascii_case("charset").then(|| v.trim().trim_matches(|c| c == '"' || c == '\''))
    })
}

/// The encoding the head of a page declares: an XML declaration at its
/// very start, or a `<meta charset>` or `<meta http-equiv=content-type>`,
/// found by the HTML standard's prescan.
fn prescan(bytes: &[u8]) -> Option<&'static Encoding> {
    let b = &bytes[..bytes.len().min(PRESCAN)];
    if let Some(e) = xml_declaration(b) {
        return Some(e);
    }
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            i = find(b, i + 4, b"-->")? + 3;
        } else if starts_with_ci(rest, b"<meta") && rest.get(5).is_some_and(|&c| is_space(c) || c == b'/') {
            i += 5;
            if let Some(e) = meta(b, &mut i) {
                return Some(e);
            }
        } else if starts_with_ci(rest, b"<body") {
            return None;
        } else if rest.len() > 1
            && rest[0] == b'<'
            && (rest[1].is_ascii_alphabetic() || (rest[1] == b'/' && rest.get(2).is_some_and(u8::is_ascii_alphabetic)))
        {
            i += 1;
            while i < b.len() && !is_space(b[i]) && b[i] != b'>' {
                i += 1;
            }
            while attribute(b, &mut i).is_some() {}
        } else if rest.starts_with(b"<!") || rest.starts_with(b"</") || rest.starts_with(b"<?") {
            i = find(b, i + 2, b">")? + 1;
        } else {
            i += 1;
        }
    }
    None
}

/// The attributes of a `<meta>` tag whose name `i` is just past.
fn meta(b: &[u8], i: &mut usize) -> Option<&'static Encoding> {
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut pragma = false;
    let mut need_pragma: Option<bool> = None;
    let mut charset: Option<&'static Encoding> = None;
    while let Some((name, value)) = attribute(b, i) {
        if seen.contains(&name) {
            continue;
        }
        match name.as_slice() {
            b"http-equiv" => pragma |= value.eq_ignore_ascii_case(b"content-type"),
            b"content" if charset.is_none() => {
                if let Some(e) = charset_in_content(&value) {
                    charset = Some(e);
                    need_pragma = Some(true);
                }
            }
            b"charset" => {
                charset = Encoding::for_label(&value);
                need_pragma = Some(false);
            }
            _ => {}
        }
        seen.push(name);
    }
    let found = match need_pragma? {
        true if !pragma => return None,
        _ => charset?,
    };
    Some(if found == UTF_16BE || found == UTF_16LE {
        UTF_8
    } else if found == X_USER_DEFINED {
        WINDOWS_1252
    } else {
        found
    })
}

/// The HTML standard's "get an attribute" step: the next attribute of the
/// tag at `i`, with its name lower-cased, or none at the tag's end.
fn attribute(b: &[u8], i: &mut usize) -> Option<(Vec<u8>, Vec<u8>)> {
    while *i < b.len() && (is_space(b[*i]) || b[*i] == b'/') {
        *i += 1;
    }
    if *i >= b.len() || b[*i] == b'>' {
        return None;
    }
    let mut name = Vec::new();
    while *i < b.len() {
        let c = b[*i];
        if (c == b'=' && !name.is_empty()) || is_space(c) || c == b'/' || c == b'>' {
            break;
        }
        name.push(c.to_ascii_lowercase());
        *i += 1;
    }
    while *i < b.len() && is_space(b[*i]) {
        *i += 1;
    }
    if b.get(*i) != Some(&b'=') {
        return Some((name, Vec::new()));
    }
    *i += 1;
    while *i < b.len() && is_space(b[*i]) {
        *i += 1;
    }
    let mut value = Vec::new();
    match b.get(*i) {
        Some(&q) if q == b'"' || q == b'\'' => {
            *i += 1;
            while *i < b.len() && b[*i] != q {
                value.push(b[*i].to_ascii_lowercase());
                *i += 1;
            }
            *i += 1;
        }
        _ => {
            while *i < b.len() && !is_space(b[*i]) && b[*i] != b'>' {
                value.push(b[*i].to_ascii_lowercase());
                *i += 1;
            }
        }
    }
    Some((name, value))
}

/// The HTML standard's "extract a character encoding from a meta element".
fn charset_in_content(s: &[u8]) -> Option<&'static Encoding> {
    let mut i = 0;
    loop {
        let at = find_ci(s, i, b"charset")?;
        i = at + 7;
        while s.get(i).is_some_and(|&c| is_space(c)) {
            i += 1;
        }
        if s.get(i) == Some(&b'=') {
            break;
        }
    }
    i += 1;
    while s.get(i).is_some_and(|&c| is_space(c)) {
        i += 1;
    }
    let value = match s.get(i) {
        Some(&q) if q == b'"' || q == b'\'' => {
            let end = s[i + 1..].iter().position(|&c| c == q)?;
            &s[i + 1..i + 1 + end]
        }
        Some(_) => {
            let end = s[i..].iter().position(|&c| is_space(c) || c == b';').unwrap_or(s.len() - i);
            &s[i..i + end]
        }
        None => return None,
    };
    Encoding::for_label(value)
}

/// The encoding an XML declaration at the very start names.
fn xml_declaration(b: &[u8]) -> Option<&'static Encoding> {
    let end = find(b, 0, b"?>")?;
    let decl = b.strip_prefix(b"<?xml")?.get(..end.checked_sub(5)?)?;
    let at = find(decl, 0, b"encoding")? + 8;
    let rest = decl[at..].trim_ascii_start().strip_prefix(b"=")?.trim_ascii_start();
    let q = *rest.first().filter(|&&q| q == b'"' || q == b'\'')?;
    let value = &rest[1..1 + rest[1..].iter().position(|&c| c == q)?];
    Encoding::for_label(value)
}

fn is_space(c: u8) -> bool {
    matches!(c, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

fn starts_with_ci(s: &[u8], prefix: &[u8]) -> bool {
    s.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix))
}

fn find(s: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    s.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| from + p)
}

fn find_ci(s: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    s.get(from..)?.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle)).map(|p| from + p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{EUC_JP, ISO_2022_JP, SHIFT_JIS};

    const PROSE: &str = "ある日の暮方の事である。一人の下人が、羅生門の下で雨やみを待っていた。\
        広い門の下には、この男のほかに誰もいない。ただ、所々丹塗の剥げた、大きな円柱に、\
        蟋蟀が一匹とまっている。羅生門が、朱雀大路にある以上は、この男のほかにも、\
        雨やみをする市女笠や揉烏帽子が、もう二三人はありそうなものである。";

    fn page(head: &str) -> String {
        format!("<!DOCTYPE html><html><head>{head}<title>羅生門</title></head><body><p>{PROSE}</p></body></html>")
    }

    fn encoded(encoding: &'static Encoding, s: &str) -> Vec<u8> {
        let (bytes, _, unmappable) = encoding.encode(s);
        assert!(!unmappable, "{}", encoding.name());
        bytes.into_owned()
    }

    #[test]
    fn japanese_encodings_decode_however_they_are_named() {
        for encoding in [UTF_8, SHIFT_JIS, EUC_JP, ISO_2022_JP] {
            let label = encoding.name();
            let cases = [
                ("by the header", page(""), Some(format!("text/html; charset=\"{label}\""))),
                ("by meta charset", page(&format!("<meta charset={label}>")), None),
                (
                    "by http-equiv",
                    page(&format!("<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset={label}\">")),
                    Some("text/html".to_string()),
                ),
                ("by nothing", page(""), None),
                ("by an .jp host and nothing else", page(""), Some("text/html".to_string())),
            ];
            for (how, html, content_type) in cases {
                let bytes = encoded(encoding, &html);
                let text = decode(&bytes, content_type.as_deref(), Some("www.example.co.jp"));
                assert!(text.contains(PROSE), "{label} {how}: {text}");
            }
        }
    }

    #[test]
    fn the_header_outranks_the_page_and_a_bom_outranks_both() {
        let html = page("<meta charset=\"euc-jp\">");
        let sjis = encoded(SHIFT_JIS, &html);
        assert!(decode(&sjis, Some("text/html; charset=Shift_JIS"), None).contains(PROSE));
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend_from_slice(html.as_bytes());
        assert!(decode(&bom, Some("text/html; charset=Shift_JIS"), None).contains(PROSE));
    }

    #[test]
    fn a_declaration_after_comments_and_scripts_is_found() {
        let comment = format!("<!-- {} -->", "-".repeat(4000));
        let html = page(&format!(
            "{comment}<script src=\"a.js\"></script><meta content='text/html; charset=shift_jis' http-equiv=content-type>"
        ));
        let bytes = encoded(SHIFT_JIS, &html);
        assert_eq!(prescan(&bytes), Some(SHIFT_JIS));
        assert!(decode(&bytes, None, None).contains(PROSE));
    }

    #[test]
    fn a_content_charset_without_http_equiv_is_ignored() {
        let html = "<meta content=\"text/html; charset=euc-jp\"><p>x</p>";
        assert_eq!(prescan(html.as_bytes()), None);
        let declared_after_body = "<html><body><meta charset=euc-jp>";
        assert_eq!(prescan(declared_after_body.as_bytes()), None);
        assert_eq!(prescan(b"<meta charset=\"utf-16le\">"), Some(UTF_8));
    }

    #[test]
    fn an_xml_declaration_names_the_encoding() {
        let html = format!("<?xml version=\"1.0\" encoding=\"Shift_JIS\"?>\n{}", page(""));
        let bytes = encoded(SHIFT_JIS, &html);
        assert_eq!(prescan(&bytes), Some(SHIFT_JIS));
    }
}
