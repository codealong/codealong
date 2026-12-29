//! Changing one entry of another program's JSON file (a harness's settings or state) while
//! leaving the rest as that program wrote it: every other value keeps its text, and every key
//! its place.

use serde::Deserialize;

/// A JSON value from another program's file: text left as it was, or an object opened up to
/// change, its keys in their order.
pub enum Node {
    Raw(Box<serde_json::value::RawValue>),
    Object(Vec<(String, Node)>),
}

impl Node {
    /// An object's entries, their values left as text.
    pub fn entries(text: &str) -> anyhow::Result<Vec<(String, Node)>> {
        let Entries(entries) = serde_json::from_str(text)?;
        Ok(entries.into_iter().map(|(k, v)| (k, Node::Raw(v))).collect())
    }

    /// The object under `key` in `entries` (the last, as JSON.parse takes it), opened up, and made
    /// when it's missing or null.
    pub fn object_in<'a>(entries: &'a mut Vec<(String, Node)>, key: &str) -> anyhow::Result<&'a mut Vec<(String, Node)>> {
        let i = match entries.iter().rposition(|(k, _)| k == key) {
            Some(i) => i,
            None => {
                entries.push((key.to_string(), Node::Object(Vec::new())));
                entries.len() - 1
            }
        };
        if let Node::Raw(raw) = &entries[i].1 {
            let opened = if raw.get() == "null" { Vec::new() } else { Node::entries(raw.get())? };
            entries[i].1 = Node::Object(opened);
        }
        match &mut entries[i].1 {
            Node::Object(inner) => Ok(inner),
            Node::Raw(_) => unreachable!(),
        }
    }

}

impl serde::Serialize for Node {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Node::Raw(raw) => raw.serialize(s),
            Node::Object(entries) => {
                let mut map = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// An object's entries in the order they're written, each value as its text.
struct Entries(Vec<(String, Box<serde_json::value::RawValue>)>);

impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Entries;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Entries, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Entries(entries))
            }
        }
        d.deserialize_map(Visit)
    }
}

/// Strips `//` and `/* */` comments and trailing commas before `}` or `]` from JSONC text while
/// leaving string literals intact.
pub fn strip_comments(text: &str) -> String {
    fn pass(text: &str, mut outside: impl FnMut(char, &mut std::iter::Peekable<std::str::Chars>, &mut String)) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        let mut in_string = false;
        while let Some(c) = chars.next() {
            if in_string {
                out.push(c);
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' => in_string = false,
                    _ => {}
                }
            } else if c == '"' {
                in_string = true;
                out.push(c);
            } else {
                outside(c, &mut chars, &mut out);
            }
        }
        out
    }
    let uncommented = pass(text, |c, chars, out| match (c, chars.peek()) {
        ('/', Some('/')) => {
            while chars.peek().is_some_and(|&n| n != '\n') {
                chars.next();
            }
        }
        ('/', Some('*')) => {
            chars.next();
            let mut last = ' ';
            for n in chars.by_ref() {
                if last == '*' && n == '/' {
                    break;
                }
                last = n;
            }
        }
        _ => out.push(c),
    });
    pass(&uncommented, |c, chars, out| {
        let closes = || chars.clone().find(|n| !n.is_whitespace()).is_some_and(|n| n == '}' || n == ']');
        if c != ',' || !closes() {
            out.push(c);
        }
    })
}

/// Parses JSON or JSONC (`//`, `/* */`, trailing commas) into a `serde_json::Value`.
pub fn parse_jsonc(text: &str) -> anyhow::Result<serde_json::Value> {
    Ok(serde_json::from_str(&strip_comments(text))?)
}

/// Sets a top-level `key` to JSON-encoded `value_json` inside a JSON or JSONC object while
/// preserving every comment, blank line, and surrounding entry as written. Returns an error and
/// never alters an unparseable or non-object document.
pub fn set_jsonc_top_level(text: &str, key: &str, value_json: &str) -> anyhow::Result<String> {
    let parsed = parse_jsonc(text)?;
    if !parsed.is_object() {
        anyhow::bail!("expected a JSON object at top level");
    }
    let want: serde_json::Value = serde_json::from_str(value_json)?;
    let out = match find_top_level_value_span(text, key) {
        Some((start, end)) => format!("{}{}{}", &text[..start], value_json, &text[end..]),
        None => insert_top_level_entry(text, key, value_json)?,
    };
    let after = parse_jsonc(&out)?;
    if after.get(key) != Some(&want) {
        anyhow::bail!("updated JSONC didn't read back the expected value for {key:?}");
    }
    Ok(out)
}

/// Skips whitespace and JSONC comments from `pos`, returning the byte offset of the next token.
fn skip_ws_and_comments(bytes: &[u8], mut pos: usize) -> usize {
    let n = bytes.len();
    while pos < n {
        match bytes[pos] {
            b' ' | b'\t' | b'\r' | b'\n' => pos += 1,
            b'/' if pos + 1 < n && bytes[pos + 1] == b'/' => {
                pos += 2;
                while pos < n && bytes[pos] != b'\n' {
                    pos += 1;
                }
            }
            b'/' if pos + 1 < n && bytes[pos + 1] == b'*' => {
                pos += 2;
                while pos + 1 < n && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                    pos += 1;
                }
                pos = (pos + 2).min(n);
            }
            _ => break,
        }
    }
    pos
}

/// Advances past a double-quoted JSON string starting at `pos` (`bytes[pos] == b'"'`), returning
/// the byte offset immediately after the closing quote.
fn skip_string(bytes: &[u8], mut pos: usize) -> Option<usize> {
    if bytes.get(pos) != Some(&b'"') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() {
        match bytes[pos] {
            b'\\' => pos += 2,
            b'"' => return Some(pos + 1),
            _ => pos += 1,
        }
    }
    None
}

/// Advances past any JSON value starting at `pos`, returning `(start, end)`.
fn skip_value(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let first = *bytes.get(start)?;
    match first {
        b'"' => Some((start, skip_string(bytes, start)?)),
        b'{' | b'[' => {
            let mut pos = start + 1;
            let mut depth = 1usize;
            while pos < bytes.len() && depth > 0 {
                pos = skip_ws_and_comments(bytes, pos);
                match *bytes.get(pos)? {
                    b'"' => pos = skip_string(bytes, pos)?,
                    b'{' | b'[' => {
                        depth += 1;
                        pos += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        pos += 1;
                    }
                    _ => pos += 1,
                }
            }
            (depth == 0).then_some((start, pos))
        }
        _ => {
            let mut pos = start;
            while pos < bytes.len() && !matches!(bytes[pos], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n' | b'/') {
                pos += 1;
            }
            (pos > start).then_some((start, pos))
        }
    }
}

/// Finds the byte span `(start, end)` of the last top-level entry's value matching `target_key`.
fn find_top_level_value_span(text: &str, target_key: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut pos = skip_ws_and_comments(bytes, 0);
    if bytes.get(pos) != Some(&b'{') {
        return None;
    }
    pos += 1;
    let mut found = None;
    loop {
        pos = skip_ws_and_comments(bytes, pos);
        match bytes.get(pos) {
            Some(b'}') | None => break,
            Some(b'"') => {
                let end_key = skip_string(bytes, pos)?;
                let decoded: String = serde_json::from_str(&text[pos..end_key]).ok()?;
                pos = skip_ws_and_comments(bytes, end_key);
                if bytes.get(pos) != Some(&b':') {
                    return None;
                }
                pos = skip_ws_and_comments(bytes, pos + 1);
                let span = skip_value(bytes, pos)?;
                if decoded == target_key {
                    found = Some(span);
                }
                pos = skip_ws_and_comments(bytes, span.1);
                if bytes.get(pos) == Some(&b',') {
                    pos += 1;
                }
            }
            _ => return None,
        }
    }
    found
}

/// Inserts a new top-level `"key": value_json` entry right before the outer closing `}`, keeping
/// indentation and any existing comments or trailing commas intact.
fn insert_top_level_entry(text: &str, key: &str, value_json: &str) -> anyhow::Result<String> {
    let bytes = text.as_bytes();
    let open = skip_ws_and_comments(bytes, 0);
    if bytes.get(open) != Some(&b'{') {
        anyhow::bail!("expected a JSON object at top level");
    }
    let (close, last_token_end, has_entries, has_trailing_comma, indent) = scan_top_level_end(text, open)?;
    let entry = format!("{}: {value_json}", serde_json::to_string(key)?);
    let multiline = text.contains('\n');
    if !has_entries {
        let between = &text[open + 1..close];
        if !multiline {
            return Ok(format!("{}{}{entry} {}", &text[..open + 1], if between.trim().is_empty() { " " } else { between }, &text[close..]));
        }
        let mut out = String::with_capacity(text.len() + entry.len() + 16);
        out.push_str(&text[..open + 1]);
        let trimmed = between.trim_end_matches([' ', '\t']);
        out.push_str(trimmed);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&indent);
        out.push_str(&entry);
        out.push('\n');
        let close_indent = between.rsplit('\n').next().unwrap_or("");
        if close_indent.chars().all(|c| c == ' ' || c == '\t') {
            out.push_str(close_indent);
        }
        out.push_str(&text[close..]);
        return Ok(out);
    }
    let comma = if has_trailing_comma { "" } else { "," };
    let mut out = String::with_capacity(text.len() + entry.len() + 16);
    out.push_str(&text[..last_token_end]);
    out.push_str(comma);
    let between = &text[last_token_end..close];
    if multiline {
        out.push_str(between.trim_end_matches([' ', '\t']));
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&indent);
        out.push_str(&entry);
        out.push('\n');
        let close_indent = between.rsplit('\n').next().unwrap_or("");
        if close_indent.chars().all(|c| c == ' ' || c == '\t') {
            out.push_str(close_indent);
        }
    } else {
        out.push_str(between);
        out.push(' ');
        out.push_str(&entry);
        out.push(' ');
    }
    out.push_str(&text[close..]);
    Ok(out)
}

/// Scans top-level entries starting after `open` (`{`) to locate the closing `}`, the byte offset
/// after the last value or comma, whether any entries exist, whether a trailing comma is present,
/// and the indentation used for top-level keys.
fn scan_top_level_end(text: &str, open: usize) -> anyhow::Result<(usize, usize, bool, bool, String)> {
    let bytes = text.as_bytes();
    let mut pos = open + 1;
    let mut last_token_end = open + 1;
    let mut has_entries = false;
    let mut has_trailing_comma = false;
    let mut indent = "  ".to_string();
    loop {
        let next = skip_ws_and_comments(bytes, pos);
        match bytes.get(next) {
            Some(b'}') => return Ok((next, last_token_end, has_entries, has_trailing_comma, indent)),
            Some(b'"') => {
                if !has_entries {
                    if let Some(found) = line_indent(text, next) {
                        indent = found;
                    }
                }
                let end_key = skip_string(bytes, next).ok_or_else(|| anyhow::anyhow!("unterminated key string"))?;
                let colon = skip_ws_and_comments(bytes, end_key);
                if bytes.get(colon) != Some(&b':') {
                    anyhow::bail!("expected `:` after key");
                }
                let val_start = skip_ws_and_comments(bytes, colon + 1);
                let (_, val_end) = skip_value(bytes, val_start).ok_or_else(|| anyhow::anyhow!("expected value"))?;
                has_entries = true;
                last_token_end = val_end;
                let after = skip_ws_and_comments(bytes, val_end);
                if bytes.get(after) == Some(&b',') {
                    has_trailing_comma = true;
                    last_token_end = after + 1;
                    pos = after + 1;
                } else {
                    has_trailing_comma = false;
                    pos = val_end;
                }
            }
            _ => anyhow::bail!("unexpected token in JSONC object"),
        }
    }
}

fn line_indent(text: &str, pos: usize) -> Option<String> {
    let nl = text[..pos].rfind('\n')?;
    let candidate = &text[nl + 1..pos];
    (!candidate.is_empty() && candidate.chars().all(|c| c == ' ' || c == '\t')).then(|| candidate.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_update_preserves_comments_trailing_commas_and_indent() {
        let src = "{\n    // User editor settings\n    \"editor.fontSize\": 14, // keep inline\n    \"telemetry.telemetryLevel\": \"all\", /* old */\n}\n";
        let updated = set_jsonc_top_level(src, "telemetry.telemetryLevel", "\"off\"").unwrap();
        assert!(updated.contains("// User editor settings"));
        assert!(updated.contains("// keep inline"));
        assert!(updated.contains("/* old */"));
        assert_eq!(parse_jsonc(&updated).unwrap()["telemetry.telemetryLevel"], "off");

        let added = set_jsonc_top_level(src, "share", "\"disabled\"").unwrap();
        assert!(added.contains("// User editor settings"));
        assert!(added.contains("    \"share\": \"disabled\""));
        assert_eq!(parse_jsonc(&added).unwrap()["share"], "disabled");
        assert_eq!(parse_jsonc(&added).unwrap()["editor.fontSize"], 14);
    }

    #[test]
    fn jsonc_insert_handles_no_trailing_comma_empty_object_and_urls() {
        let no_comma = "{\n  \"url\": \"https://example.com//not-a-comment\" // trailing note\n}\n";
        let added = set_jsonc_top_level(no_comma, "telemetry.telemetryLevel", "\"off\"").unwrap();
        assert!(added.contains("\"https://example.com//not-a-comment\", // trailing note"));
        assert_eq!(parse_jsonc(&added).unwrap()["telemetry.telemetryLevel"], "off");

        let empty = "{}\n";
        let filled = set_jsonc_top_level(empty, "share", "\"disabled\"").unwrap();
        assert_eq!(parse_jsonc(&filled).unwrap()["share"], "disabled");

        let commented_empty = "{\n  // keep comment in empty object\n}\n";
        let filled_commented = set_jsonc_top_level(commented_empty, "share", "\"disabled\"").unwrap();
        assert!(filled_commented.contains("// keep comment in empty object"));
        assert_eq!(parse_jsonc(&filled_commented).unwrap()["share"], "disabled");

        assert!(set_jsonc_top_level("{ broken", "share", "\"disabled\"").is_err());
        assert!(set_jsonc_top_level("[1, 2]", "share", "\"disabled\"").is_err());
    }
}
