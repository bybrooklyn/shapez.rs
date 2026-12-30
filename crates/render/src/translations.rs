//! Upstream's translations (`translations/base-*.yaml`, `translations.js`):
//! read at run time from the upstream checkout, English first and the
//! chosen language over it, as `matchDataRecursive` copies it.
//!
//! The files use a small part of YAML (nested maps, lists, plain, quoted and
//! block scalars, anchors and aliases), which [`parse_yaml`] reads; the
//! differential test checks it against js-yaml on every language.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// One language's strings by dotted path (list items by index), in file
/// order.
pub type Strings = Vec<(String, String)>;

/// English, with one language's strings over it.
#[derive(Debug, Clone, Default)]
pub struct Translations {
    en: HashMap<String, String>,
    lang: HashMap<String, String>,
}

impl Translations {
    pub fn new(en: Strings, lang: Strings) -> Translations {
        Translations {
            en: en.into_iter().collect(),
            lang: lang.into_iter().collect(),
        }
    }

    /// `T.<path>`: the language's string where it has a non-empty one
    /// (`matchDataRecursive` copies only truthy values), else English.
    pub fn get(&self, path: &str) -> Option<&str> {
        match self.lang.get(path) {
            Some(s) if !s.is_empty() && self.en.contains_key(path) => Some(s),
            _ => self.en.get(path).map(String::as_str),
        }
    }
}

/// `LANGUAGES` (`languages.ts`): id, name, code and region, in its order.
pub const LANGUAGES: [(&str, &str, &str, &str); 26] = [
    ("en", "English", "en", ""),
    ("zh-CN", "简体中文", "zh", "CN"),
    ("zh-TW", "繁體中文", "zh", "TW"),
    ("ja", "日本語", "ja", ""),
    ("kor", "한국어", "ko", ""),
    ("cs", "Čeština", "cs", ""),
    ("da", "Dansk", "da", ""),
    ("de", "Deutsch", "de", ""),
    ("es-419", "Español", "es", ""),
    ("fr", "Français", "fr", ""),
    ("it", "Italiano", "it", ""),
    ("hu", "Magyar", "hu", ""),
    ("nl", "Nederlands", "nl", ""),
    ("no", "Norsk", "no", ""),
    ("pl", "Polski", "pl", ""),
    ("pt-PT", "Português", "pt", "PT"),
    ("pt-BR", "Português - Brasil", "pt", "BR"),
    ("ro", "Română", "ro", ""),
    ("ru", "Русский", "ru", ""),
    ("fi", "Suomi", "fi", ""),
    ("sv", "Svenska", "sv", ""),
    ("tr", "Türkçe", "tr", ""),
    ("uk", "Українська", "uk", ""),
    ("he", "עברית", "he", ""),
    ("ar", "العربية", "ar", ""),
    ("bg", "Български", "bg", ""),
];

/// A language's name in its own language (`LANGUAGES[id].name`).
pub fn language_name(id: &str) -> Option<&'static str> {
    LANGUAGES.iter().find(|l| l.0 == id).map(|l| l.1)
}

/// The translation file of a language: `base-<code>[-<region>]`, as
/// `loadTranslationData` imports it. Upstream's Korean and Czech ids name
/// files that don't exist (`base-ko`, `base-cs`; the files are `base-kor`
/// and `base-cz`), so the game fails to load in them; these read the files
/// that do.
pub fn language_file(id: &str) -> Option<String> {
    let (_, _, code, region) = LANGUAGES.iter().find(|l| l.0 == id)?;
    Some(match (*code, *region) {
        ("ko", _) => "kor".to_string(),
        ("cs", _) => "cz".to_string(),
        (code, "") => code.to_string(),
        (code, region) => format!("{code}-{region}"),
    })
}

/// `autoDetectLanguageId` over the system's preferred locales (`de-DE`,
/// `en_US.UTF-8`, ...), with `mapLanguageCodeToId`'s matches in order:
/// the code or the locale's base, then the code's base.
pub fn detect_language(locales: &[String]) -> &'static str {
    for locale in locales {
        let key = locale
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_lowercase();
        let short = key.split('-').next().unwrap_or("");
        if key.is_empty() {
            continue;
        }
        let codes = || LANGUAGES.iter().map(|l| (l.0, l.2.to_lowercase()));
        if let Some((id, _)) = codes().find(|(_, c)| *c == key || c == short) {
            return id;
        }
        let bases = || codes().map(|(id, c)| (id, c.split('-').next().unwrap_or("").to_string()));
        if let Some((id, _)) = bases().find(|(_, c)| *c == key || c == short) {
            return id;
        }
    }
    "en"
}

static CURRENT: RwLock<Option<Arc<Translations>>> = RwLock::new(None);

/// A language's file among the resources.
pub fn language_path(id: &str) -> Option<String> {
    Some(format!("translations/base-{}.yaml", language_file(id)?))
}

/// Whether the browser build is still fetching a language's strings.
pub fn is_on_its_way(id: &str) -> bool {
    language_path(id).is_some_and(|p| crate::resources::Resources::is_on_its_way(&p))
}

/// Asks the browser build to fetch a language's strings.
pub fn want(id: &str) {
    if let Some(p) = language_path(id) {
        crate::resources::Resources::want(&p);
    }
}

/// Reads `base-<file>.yaml` from upstream's translations (built in, or
/// `$SHAPEZ_UPSTREAM`'s).
pub fn load_file(file: &str) -> Result<Strings, String> {
    let rel = format!("translations/base-{file}.yaml");
    let bytes = crate::resources::Resources::default_source()
        .read(&rel)
        .ok_or_else(|| format!("{rel}: missing"))?;
    let text = std::str::from_utf8(&bytes).map_err(|e| format!("{rel}: {e}"))?;
    parse_yaml(text).map_err(|e| format!("{rel}: {e}"))
}

/// English strings shapez.rs words differently from upstream: the about
/// page, which upstream writes in Tobias Springer's first person, credits
/// the people behind shapez without speaking for him, and says what this
/// rewrite is. Other languages keep their translation of `about.body` and
/// get `about.rewrite` in English after it.
const ENGLISH_OVERRIDES: &[(&str, &str)] = &[
    (
        "about.body",
        "shapez is open source. It was created by <a href=\"https://github.com/tobspr\" target=\"_blank\">Tobias Springer</a> (tobspr Games) and is now kept going by the people behind <a href=\"https://github.com/tobspr-games/shapez-community-edition\" target=\"_blank\">shapez Community Edition</a>.<br><br>\
If you want to contribute, check out <a href=\"<githublink>\" target=\"_blank\">shapez on GitHub</a>.<br><br>\
This game wouldn't have been possible without the great Discord community around it - You should really join the <a href=\"<discordlink>\" target=\"_blank\">Discord server</a>!<br><br>\
The soundtrack was made by <a href=\"https://soundcloud.com/pettersumelius\" target=\"_blank\">Peppsen</a> - He's awesome.<br><br>\
And thanks to <a href=\"https://github.com/niklas-dahl\" target=\"_blank\">Niklas</a>, whose Factorio sessions with Tobias are where shapez began.",
    ),
    (
        "about.rewrite",
        "This version is shapez.rs, a rewrite of shapez Community Edition in Rust: the same game, rules, look and sound, drawn by its own renderer instead of a browser, and able to open your Community Edition savegames. It isn't made by tobspr Games.",
    ),
];

/// Upstream's English with [`ENGLISH_OVERRIDES`] applied.
fn english() -> Result<Strings, String> {
    let mut en = load_file("en")?;
    for (key, value) in ENGLISH_OVERRIDES {
        match en.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value.to_string(),
            None => en.push((key.to_string(), value.to_string())),
        }
    }
    Ok(en)
}

/// Switches the strings to the language whose file is `base-<file>.yaml`
/// (`"en"` for English alone).
pub fn set_language(file: &str) -> Result<(), String> {
    let en = english()?;
    let lang = if file == "en" {
        Vec::new()
    } else {
        load_file(file)?
    };
    *CURRENT.write().unwrap() = Some(Arc::new(Translations::new(en, lang)));
    *FILE.write().unwrap() = file.to_string();
    Ok(())
}

static FILE: RwLock<String> = RwLock::new(String::new());

/// The file of the language the strings are in (`"en"`, `"zh-CN"`,
/// `"kor"`, ...): the `lang` attribute upstream sets, which picks the
/// fallback fonts.
pub fn current_file() -> String {
    let file = FILE.read().unwrap();
    if file.is_empty() {
        "en".to_string()
    } else {
        file.clone()
    }
}

/// `updateApplicationLanguage(id)` for a `LANGUAGES` id (English for an
/// unknown one).
pub fn set_language_id(id: &str) -> Result<(), String> {
    set_language(&language_file(id).unwrap_or_else(|| "en".to_string()))
}

/// Switches to strings made elsewhere (a test's pseudo-language).
pub fn set_translations(t: Translations) {
    *CURRENT.write().unwrap() = Some(Arc::new(t));
}

/// English with every letter outside markup swapped for an accented one
/// (`a` → `á`): text drawn from it has no plain ASCII letters, so any
/// that show were never looked up.
pub fn pseudo_english() -> Result<Translations, String> {
    let en = english()?;
    let lang = en.iter().map(|(k, v)| (k.clone(), pseudo(v))).collect();
    Ok(Translations::new(en, lang))
}

fn pseudo(text: &str) -> String {
    const LOWER: [char; 26] = [
        'á', 'ƀ', 'ç', 'đ', 'é', 'ƒ', 'ĝ', 'ĥ', 'í', 'ĵ', 'ķ', 'ĺ', 'ɱ', 'ñ', 'ó', 'þ', 'ʠ', 'ŕ',
        'š', 'ţ', 'ú', 'ṽ', 'ŵ', 'ẋ', 'ý', 'ž',
    ];
    const UPPER: [char; 26] = [
        'Á', 'Ɓ', 'Ç', 'Đ', 'É', 'Ƒ', 'Ĝ', 'Ĥ', 'Í', 'Ĵ', 'Ķ', 'Ĺ', 'Ṁ', 'Ñ', 'Ó', 'Ƥ', 'Ǫ', 'Ŕ',
        'Š', 'Ţ', 'Ú', 'Ṽ', 'Ŵ', 'Ẋ', 'Ý', 'Ž',
    ];
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {}
        }
        out.push(match c {
            'a'..='z' if !in_tag => LOWER[(c as u8 - b'a') as usize],
            'A'..='Z' if !in_tag => UPPER[(c as u8 - b'A') as usize],
            _ => c,
        });
    }
    out
}

fn current() -> Arc<Translations> {
    if let Some(t) = CURRENT.read().unwrap().as_ref() {
        return t.clone();
    }
    let en = english().expect("upstream's base-en.yaml");
    let t = Arc::new(Translations::new(en, Vec::new()));
    *CURRENT.write().unwrap() = Some(t.clone());
    t
}

/// Whether upstream has a string at `path`.
pub fn has(path: &str) -> bool {
    current().get(path).is_some()
}

/// `T.<path>` in the current language; the path itself when upstream has
/// no such string.
pub fn t(path: &str) -> String {
    current()
        .get(path)
        .map_or_else(|| path.to_string(), str::to_string)
}

#[cfg(test)]
mod language_tests {
    use super::*;

    #[test]
    fn every_language_has_its_file() {
        for (id, ..) in LANGUAGES {
            let file = language_file(id).unwrap();
            load_file(&file).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn detection_matches_upstreams() {
        let d = |l: &[&str]| detect_language(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(d(&["de-DE"]), "de");
        assert_eq!(d(&["de_AT.UTF-8"]), "de");
        // The first language whose code is `zh` (`zh-CN`): upstream
        // compares codes, not regions.
        assert_eq!(d(&["zh-TW"]), "zh-CN");
        assert_eq!(d(&["pt-BR"]), "pt-PT");
        assert_eq!(d(&["ko-KR"]), "kor");
        assert_eq!(d(&["xx", "fr-CA"]), "fr");
        assert_eq!(d(&["C", "POSIX"]), "en");
        assert_eq!(d(&[]), "en");
    }
}

// ---------------------------------------------------------------------------
// The YAML reader.

#[derive(Debug, Clone)]
enum Node {
    Scalar(String),
    Map(Vec<(String, Node)>),
    List(Vec<Node>),
}

struct Line<'a> {
    indent: usize,
    /// Without the indentation; not trimmed at the end.
    text: &'a str,
    /// 1-based, for errors.
    number: usize,
}

struct Parser<'a> {
    lines: Vec<Line<'a>>,
    pos: usize,
    anchors: HashMap<String, Node>,
}

/// Parses a translation file into its strings by dotted path.
pub fn parse_yaml(text: &str) -> Result<Strings, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = text
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let indent = l.len() - l.trim_start_matches(' ').len();
            Line {
                indent,
                text: &l[indent..],
                number: i + 1,
            }
        })
        .collect();
    let mut p = Parser {
        lines,
        pos: 0,
        anchors: HashMap::new(),
    };
    p.skip_blank();
    // A document start marker.
    if p.peek()
        .is_some_and(|l| l.indent == 0 && l.text.trim_end() == "---")
    {
        p.pos += 1;
        p.skip_blank();
    }
    let root = match p.peek() {
        None => Node::Map(Vec::new()),
        Some(l) => {
            let indent = l.indent;
            p.block(indent)?
        }
    };
    let mut out = Vec::new();
    flatten(&root, "", &mut out);
    Ok(out)
}

fn flatten(node: &Node, path: &str, out: &mut Strings) {
    let join = |k: &str| {
        if path.is_empty() {
            k.to_string()
        } else {
            format!("{path}.{k}")
        }
    };
    match node {
        Node::Scalar(s) => out.push((path.to_string(), s.clone())),
        Node::Map(entries) => {
            for (k, v) in entries {
                flatten(v, &join(k), out);
            }
        }
        Node::List(items) => {
            for (i, v) in items.iter().enumerate() {
                flatten(v, &join(&i.to_string()), out);
            }
        }
    }
}

fn is_blank_or_comment(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || t.starts_with('#')
}

/// A plain scalar's text without a trailing ` #` comment.
fn strip_comment(text: &str) -> &str {
    let mut prev_space = true;
    for (i, c) in text.char_indices() {
        if c == '#' && prev_space {
            return text[..i].trim_end();
        }
        prev_space = c == ' ' || c == '\t';
    }
    text.trim_end()
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Line<'a>> {
        self.lines.get(self.pos)
    }

    fn skip_blank(&mut self) {
        while self.peek().is_some_and(|l| is_blank_or_comment(l.text)) {
            self.pos += 1;
        }
    }

    fn err(&self, msg: &str) -> String {
        let n = self.lines.get(self.pos).map_or(0, |l| l.number);
        format!("line {n}: {msg}")
    }

    /// A map or a list whose entries start at `indent`.
    fn block(&mut self, indent: usize) -> Result<Node, String> {
        self.skip_blank();
        let is_list = self
            .peek()
            .is_some_and(|l| l.text == "-" || l.text.starts_with("- "));
        if is_list {
            let mut items = Vec::new();
            loop {
                self.skip_blank();
                let Some(l) = self.peek() else { break };
                if l.indent != indent || !(l.text == "-" || l.text.starts_with("- ")) {
                    break;
                }
                let rest = l.text[1..].trim_start();
                let col = indent + (l.text.len() - rest.len());
                let item = self.value(rest, col, indent)?;
                items.push(item);
            }
            return Ok(Node::List(items));
        }
        let mut entries = Vec::new();
        loop {
            self.skip_blank();
            let Some(l) = self.peek() else { break };
            if l.indent < indent {
                break;
            }
            if l.indent > indent {
                return Err(self.err("unexpected indentation"));
            }
            let (key, rest) = split_key(l.text).ok_or_else(|| self.err("expected key: value"))?;
            let rest_col = indent + (l.text.len() - rest.len());
            let value = self.value(rest, rest_col, indent)?;
            // A later duplicate key replaces the earlier one (js-yaml keeps
            // the first position).
            if let Some(e) = entries.iter_mut().find(|(k, _)| *k == key) {
                e.1 = value;
            } else {
                entries.push((key, value));
            }
        }
        Ok(Node::Map(entries))
    }

    /// The value after `key:` or `- ` on the current line (`rest`, which
    /// starts at column `col`); `parent` is the indentation of that line.
    /// Consumes the line and any lines the value continues on.
    fn value(&mut self, rest: &'a str, col: usize, parent: usize) -> Result<Node, String> {
        let mut rest = rest.trim_end();
        let mut col = col;
        let mut anchor = None;
        if let Some(r) = rest.strip_prefix('&') {
            let end = r.find(' ').unwrap_or(r.len());
            anchor = Some(r[..end].to_string());
            let after = r[end..].trim_start();
            col += rest.len() - after.len();
            rest = after;
        }
        self.value_with_anchor(rest, col, parent, anchor)
    }

    fn value_with_anchor(
        &mut self,
        rest: &'a str,
        col: usize,
        parent: usize,
        anchor: Option<String>,
    ) -> Result<Node, String> {
        let rest = rest.trim_end();
        let node = if let Some(name) = rest.strip_prefix('*') {
            self.pos += 1;
            let name = strip_comment(name);
            self.anchors
                .get(name)
                .cloned()
                .ok_or_else(|| self.err("unknown alias"))?
        } else if rest.is_empty() || rest.starts_with('#') {
            self.pos += 1;
            self.skip_blank();
            match self.peek() {
                // The scalar on the next line.
                Some(l)
                    if l.indent > parent
                        && (l.text.starts_with(['"', '\'', '|', '>'])
                            || (split_key(l.text).is_none()
                                && !(l.text == "-" || l.text.starts_with("- ")))) =>
                {
                    let (text, indent) = (l.text, l.indent);
                    return self.value_with_anchor(text, indent, parent, anchor);
                }
                Some(l) if l.indent > parent => {
                    let indent = l.indent;
                    self.block(indent)?
                }
                // A list may sit at its key's indentation.
                Some(l) if l.indent == parent && (l.text == "-" || l.text.starts_with("- ")) => {
                    self.block(parent)?
                }
                _ => Node::Scalar(String::new()),
            }
        } else if rest.starts_with('|') || rest.starts_with('>') {
            Node::Scalar(self.block_scalar(rest, parent)?)
        } else if rest.starts_with('"') {
            Node::Scalar(self.double_quoted(col)?)
        } else if rest.starts_with('\'') {
            Node::Scalar(self.single_quoted(col)?)
        } else if rest.starts_with("- ") {
            // A list starting on the key's line ("- - a" style): not used.
            return Err(self.err("inline list items are not supported"));
        } else {
            let text = self.plain(rest, parent);
            // YAML's null (upstream's matchDataRecursive skips it like "").
            if matches!(text.as_str(), "null" | "Null" | "NULL" | "~") {
                Node::Scalar(String::new())
            } else {
                Node::Scalar(text)
            }
        };
        if let Some(a) = anchor {
            self.anchors.insert(a, node.clone());
        }
        Ok(node)
    }

    /// A plain scalar starting with `first`, continued on more-indented
    /// lines (folded: one line break becomes a space, blank lines stay).
    fn plain(&mut self, first: &str, parent: usize) -> String {
        let mut out = strip_comment(first).to_string();
        self.pos += 1;
        let mut blanks = 0;
        while let Some(l) = self.peek() {
            if l.text.trim().is_empty() {
                blanks += 1;
                self.pos += 1;
                continue;
            }
            if l.indent <= parent || l.text.trim_start().starts_with('#') {
                break;
            }
            let text = strip_comment(l.text.trim());
            if blanks > 0 {
                out.push_str(&"\n".repeat(blanks));
            } else {
                out.push(' ');
            }
            blanks = 0;
            out.push_str(text);
            self.pos += 1;
        }
        out
    }

    /// The text of a quoted scalar from column `col` of the current line
    /// to its closing quote, with line breaks folded as YAML does.
    fn quoted_raw(&mut self, col: usize, quote: char) -> Result<Vec<String>, String> {
        let start = self.pos;
        let mut pieces: Vec<String> = Vec::new();
        let first = {
            let l = &self.lines[self.pos];
            &l.text[col - l.indent + 1..]
        };
        let mut current = first;
        loop {
            // Find the closing quote on this line.
            let bytes: Vec<(usize, char)> = current.char_indices().collect();
            let mut i = 0;
            let mut close = None;
            while i < bytes.len() {
                let (at, c) = bytes[i];
                if quote == '"' && c == '\\' {
                    i += 2;
                    continue;
                }
                if c == quote {
                    if quote == '\'' && bytes.get(i + 1).is_some_and(|&(_, n)| n == '\'') {
                        i += 2;
                        continue;
                    }
                    close = Some(at);
                    break;
                }
                i += 1;
            }
            if let Some(at) = close {
                pieces.push(current[..at].to_string());
                self.pos += 1;
                return Ok(pieces);
            }
            pieces.push(current.to_string());
            self.pos += 1;
            match self.lines.get(self.pos) {
                Some(l) => current = l.text,
                None => {
                    self.pos = start;
                    return Err(self.err("unterminated quoted string"));
                }
            }
        }
    }

    /// Joins a quoted scalar's lines: the first keeps its leading spaces
    /// and the last its trailing ones; one break is a space, each blank
    /// line a newline.
    fn fold_quoted(pieces: &[String], escaped_break: impl Fn(&str) -> bool) -> String {
        let mut out = String::new();
        let n = pieces.len();
        let mut blanks = 0;
        let mut started = false;
        for (i, p) in pieces.iter().enumerate() {
            let mut s = p.as_str();
            if i > 0 {
                s = s.trim_start_matches([' ', '\t']);
            }
            if i + 1 < n {
                s = s.trim_end_matches([' ', '\t']);
            }
            if i > 0 && i + 1 < n && s.is_empty() {
                blanks += 1;
                continue;
            }
            if started {
                if blanks > 0 {
                    out.push_str(&"\n".repeat(blanks));
                } else if !escaped_break(&out) {
                    out.push(' ');
                } else {
                    out.pop();
                }
            }
            blanks = 0;
            out.push_str(s);
            started = true;
        }
        out
    }

    fn single_quoted(&mut self, col: usize) -> Result<String, String> {
        let pieces = self.quoted_raw(col, '\'')?;
        Ok(Self::fold_quoted(&pieces, |_| false).replace("''", "'"))
    }

    fn double_quoted(&mut self, col: usize) -> Result<String, String> {
        let pieces = self.quoted_raw(col, '"')?;
        // A line ending in an odd number of backslashes escapes its break.
        let folded = Self::fold_quoted(&pieces, |s| {
            s.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1
        });
        unescape(&folded).map_err(|e| self.err(&e))
    }

    /// `|`, `|-`, `>`, `>-` (keep or strip the final newline; literal or
    /// folded), with the content indented past `parent`.
    fn block_scalar(&mut self, header: &str, parent: usize) -> Result<String, String> {
        let literal = header.starts_with('|');
        let header = strip_comment(header);
        let chomp = if header.contains('-') {
            '-'
        } else if header.contains('+') {
            '+'
        } else {
            ' '
        };
        self.pos += 1;
        let mut lines: Vec<Option<(usize, &str)>> = Vec::new();
        let mut indent = None;
        while let Some(l) = self.peek() {
            if l.text.trim().is_empty() {
                lines.push(None);
                self.pos += 1;
                continue;
            }
            if l.indent <= parent {
                break;
            }
            let block_indent = *indent.get_or_insert(l.indent);
            if l.indent < block_indent {
                break;
            }
            lines.push(Some((l.indent - block_indent, l.text)));
            self.pos += 1;
        }
        // Trailing blank lines: kept only by `+`.
        let mut trailing = 0;
        while lines.last().is_some_and(Option::is_none) {
            lines.pop();
            trailing += 1;
        }
        let mut out = String::new();
        let mut prev_more = false;
        let mut first = true;
        let mut blanks = 0;
        for line in &lines {
            let Some((extra, text)) = line else {
                blanks += 1;
                continue;
            };
            let more = *extra > 0;
            let content = format!("{}{}", " ".repeat(*extra), text);
            if !first {
                if literal {
                    out.push_str(&"\n".repeat(blanks + 1));
                } else if blanks > 0 {
                    // A break before blank lines is dropped between two
                    // normal lines, kept next to a more-indented one.
                    let n = if prev_more || more {
                        blanks + 1
                    } else {
                        blanks
                    };
                    out.push_str(&"\n".repeat(n));
                } else if prev_more || more {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            } else if blanks > 0 {
                out.push_str(&"\n".repeat(blanks));
            }
            blanks = 0;
            out.push_str(&content);
            prev_more = more;
            first = false;
        }
        match chomp {
            '-' => {}
            '+' => {
                if !lines.is_empty() {
                    out.push('\n');
                }
                out.push_str(&"\n".repeat(trailing));
            }
            _ => {
                if !lines.is_empty() {
                    out.push('\n');
                }
            }
        }
        Ok(out)
    }
}

/// Splits `key: value` (or `key:`) at the first `:` followed by a space or
/// the end, outside quotes.
fn split_key(text: &str) -> Option<(String, &str)> {
    if let Some(q) = text.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let end = text[1..].find(q)? + 1;
        let key = text[1..end].to_string();
        let rest = text[end + 1..].strip_prefix(':')?;
        return Some((key, rest.trim_start()));
    }
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            return Some((text[..i].trim_end().to_string(), text[i + 1..].trim_start()));
        }
    }
    None
}

fn unescape(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = chars.next().ok_or("dangling backslash")?;
        match e {
            'n' => out.push('\n'),
            't' | '\t' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            ' ' => out.push(' '),
            'e' => out.push('\u{1b}'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'v' => out.push('\u{b}'),
            'f' => out.push('\u{c}'),
            'N' => out.push('\u{85}'),
            '_' => out.push('\u{a0}'),
            'L' => out.push('\u{2028}'),
            'P' => out.push('\u{2029}'),
            'x' | 'u' | 'U' => {
                let n = match e {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let hex: String = chars.by_ref().take(n).collect();
                let code = u32::from_str_radix(&hex, 16).map_err(|_| "bad escape")?;
                out.push(char::from_u32(code).ok_or("bad escape")?);
            }
            other => return Err(format!("unknown escape \\{other}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(strings: &Strings, path: &str) -> String {
        strings.iter().find(|(p, _)| p == path).unwrap().1.clone()
    }

    #[test]
    fn reads_the_yaml_the_translations_use() {
        let s = parse_yaml(
            "a:\n    b: plain # comment\n    c: >-\n        one\n        two\n\n        three\n    \
             d: \"q \\\"x\\\"\n      y\"\n    e: &anchor 'it''s'\n    f: *anchor\n    list:\n        \
             - first\n        - second\n    g: |-\n        l1\n          l2\n",
        )
        .unwrap();
        assert_eq!(get(&s, "a.b"), "plain");
        assert_eq!(get(&s, "a.c"), "one two\nthree");
        assert_eq!(get(&s, "a.d"), "q \"x\" y");
        assert_eq!(get(&s, "a.e"), "it's");
        assert_eq!(get(&s, "a.f"), "it's");
        assert_eq!(get(&s, "a.list.1"), "second");
        assert_eq!(get(&s, "a.g"), "l1\n  l2");
    }

    #[test]
    fn a_language_falls_back_to_english() {
        let t = Translations::new(
            vec![("a".into(), "A".into()), ("b".into(), "B".into())],
            vec![
                ("a".into(), "Ä".into()),
                ("b".into(), "".into()),
                ("x".into(), "X".into()),
            ],
        );
        assert_eq!(t.get("a"), Some("Ä"));
        assert_eq!(t.get("b"), Some("B"));
        assert_eq!(t.get("x"), None, "keys English lacks are not added");
    }

    #[test]
    fn english_has_the_building_names() {
        assert_eq!(t("buildings.belt.default.name"), "Conveyor Belt");
    }
}
