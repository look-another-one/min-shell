//! Text helpers: notification markup, app names and line estimates.

/// The tags a sender may use. Noctalia does not advertise body markup either, so these are
/// removed and everything else, including a stray `<`, stays as written.
const TAGS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];

/// Plain text from a notification body: known tags removed, `<br>` a line break, entities decoded.
pub fn plain(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tag = &rest[start..];
        match tag.find('>') {
            Some(end) if is_known(&tag[1..end]) => {
                if name(&tag[1..end]) == "br" {
                    out.push('\n');
                }
                rest = &tag[end + 1..];
            }
            _ => {
                out.push('<');
                rest = &tag[1..];
            }
        }
    }
    out.push_str(rest);
    // `&amp;` last, so `&amp;lt;` becomes the text `&lt;` and not `<`
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// `b`, `/b`, `a href="x"` and `br/` all name a tag.
fn name(inner: &str) -> String {
    inner
        .trim_start_matches('/')
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn is_known(inner: &str) -> bool {
    TAGS.contains(&name(inner).as_str())
}

/// At most `max` characters, cut on a character boundary.
pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `org.kde.dolphin` or `some-app` look like ids rather than names.
fn looks_like_id(name: &str) -> bool {
    if name.is_empty() || name.contains(' ') {
        return false;
    }
    let (upper, lower) = (
        name.chars().any(char::is_uppercase),
        name.chars().any(char::is_lowercase),
    );
    name.contains('.') || (!upper && lower) || name.contains(['-', '_'])
}

/// `some-app` becomes `Some App`; a name that is already readable stays as it is.
pub fn pretty(name: &str) -> String {
    if !looks_like_id(name) {
        return name.to_string();
    }
    name.split(['-', '_', '.', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How many lines `text` takes when about `width` characters fit on a line.
pub fn lines(text: &str, width: usize) -> usize {
    if text.trim().is_empty() {
        return 0;
    }
    text.trim_end()
        .split('\n')
        .map(|l| l.chars().count().div_ceil(width).max(1))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_known_tags_and_keeps_the_rest() {
        assert_eq!(plain("<b>Hi</b> <a href=\"x\">there</a>"), "Hi there");
        assert_eq!(plain("a<br/>b<BR>c"), "a\nb\nc");
        assert_eq!(plain("1 < 2 and <span>x</span>"), "1 < 2 and <span>x</span>");
        assert_eq!(plain("<b"), "<b");
    }

    #[test]
    fn decodes_entities_once() {
        assert_eq!(plain("Tom &amp; Jerry &lt;3"), "Tom & Jerry <3");
        assert_eq!(plain("&amp;lt;"), "&lt;");
    }

    #[test]
    fn names_ids_nicely() {
        assert_eq!(pretty("some-app"), "Some App");
        assert_eq!(pretty("org.kde.dolphin"), "Org Kde Dolphin");
        assert_eq!(pretty("Firefox"), "Firefox");
        assert_eq!(pretty("Spotify Premium"), "Spotify Premium");
    }

    #[test]
    fn counts_lines() {
        assert_eq!(lines("", 46), 0);
        assert_eq!(lines("short", 46), 1);
        assert_eq!(lines(&"x".repeat(100), 46), 3);
        assert_eq!(lines("a\nb\n", 46), 2);
    }
}
