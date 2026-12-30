//! The Redactor, which every output sink writes through.
//!
//! It holds every secret value the process has seen until the process
//! exits. It replaces those values, and any text matching the JSON Web
//! Token (JWT) pattern `eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*`,
//! with `[redacted]`.
//!
//! Adapted from `ms-spo-cli` (`src/redact.rs`). That tool keeps some query
//! values of an address it shows; this one keeps none.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, RwLock};

use serde_json::Value;

/// What every redacted value becomes.
pub const REDACTED: &str = "[redacted]";

#[derive(Default)]
pub struct Redactor {
    secrets: RwLock<Secrets>,
}

/// A long list of runs brings thousands of signatures, so a text is compared
/// with those alone that start with the byte it has there.
#[derive(Default)]
struct Secrets {
    known: HashSet<Box<[u8]>>,
    by_first: HashMap<u8, Vec<Box<[u8]>>>,
}

impl Secrets {
    fn add(&mut self, secret: &[u8]) {
        if let Some(first) = secret.first() {
            if self.known.insert(secret.into()) {
                self.by_first.entry(*first).or_default().push(secret.into());
            }
        }
    }

    fn iter(&self) -> impl Iterator<Item = &[u8]> {
        self.known.iter().map(|secret| &**secret)
    }

    fn starting_with(&self, first: u8) -> &[Box<[u8]>] {
        self.by_first.get(&first).map_or(&[], Vec::as_slice)
    }

    /// Every occurrence in `bytes`, overlapping ones included.
    fn occurrences(&self, bytes: &[u8]) -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        for (start, first) in bytes.iter().enumerate() {
            for secret in self.starting_with(*first) {
                if bytes[start..].starts_with(secret) {
                    found.push((start, start + secret.len()));
                }
            }
        }
        found
    }
}

impl fmt::Debug for Redactor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Redactor")
            .field("secrets", &self.secret_count())
            .finish()
    }
}

impl Redactor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a secret for the rest of the process's life. Nothing is
    /// ever unregistered. An empty value is ignored, because it would match
    /// everywhere. Output is redacted line by line (see `RedactingWriter`),
    /// so each line of a multi-line value is registered as well.
    pub fn register(&self, secret: &str) {
        let mut values: Vec<&str> = vec![secret];
        if secret.contains('\n') {
            values.extend(secret.split(['\r', '\n']));
        }
        let mut secrets = self
            .secrets
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for value in values {
            // A flow could name a part of a marker as its password, and every
            // marker would go.
            if crate::untrusted::is_part_of_a_marker(value) {
                continue;
            }
            secrets.add(value.as_bytes());
        }
    }

    /// Registers each signature in the query of a signed address, as it is
    /// written there and decoded. The rest of an address gives nobody access.
    pub fn register_signatures(&self, address: &str) {
        let address = address.split('#').next().unwrap_or_default();
        let query = address.split_once('?').map_or("", |(_, query)| query);
        for pair in query.split('&') {
            let signature = pair.split_once('=');
            let signature = signature.filter(|(name, _)| name.eq_ignore_ascii_case("sig"));
            if let Some((_, written)) = signature {
                self.register(written);
                for (_, plain) in ::url::form_urlencoded::parse(pair.as_bytes()) {
                    self.register(&plain);
                }
            }
        }
    }

    /// Registers each signature that stands anywhere in free text, also in an
    /// address that is percent-encoded as a whole.
    pub fn register_signatures_in(&self, text: &str) {
        let lower = text.to_ascii_lowercase();
        for (mark, ends) in [
            ("sig=", &["&", "#"][..]),
            ("sig%3d", &["%26", "%23", "%22", "&", "#"]),
        ] {
            for (at, _) in lower.match_indices(mark) {
                let before = &lower[..at];
                let part_of_a_word = before.ends_with(|last: char| last.is_ascii_alphanumeric());
                if part_of_a_word && !before.ends_with("%3f") && !before.ends_with("%26") {
                    continue;
                }
                let start = at + mark.len();
                let rest = &lower[start..];
                let quote = |one: char| one.is_whitespace() || "\"'<>\\".contains(one);
                let end = ends.iter().filter_map(|end| rest.find(end));
                let end = end.chain(rest.find(quote)).min().unwrap_or(rest.len());
                self.register_signatures(&format!("?sig={}", &text[start..start + end]));
            }
        }
    }

    pub fn secret_count(&self) -> usize {
        self.read_secrets().known.len()
    }

    pub fn redact(&self, text: &str) -> String {
        // Replacing whole matches of valid UTF-8 or ASCII patterns with ASCII
        // keeps the text valid UTF-8; the lossy conversion never applies.
        String::from_utf8_lossy(&self.redact_bytes(text.as_bytes())).into_owned()
    }

    /// Whether `text` holds a registered secret or a JWT-shaped run.
    pub fn recognises(&self, text: &str) -> bool {
        self.recognises_bytes(text.as_bytes())
    }

    /// Whether `bytes` hold a registered secret or a JWT-shaped run
    /// anywhere, JSON syntax and numbers included.
    pub fn recognises_bytes(&self, bytes: &[u8]) -> bool {
        !self.spans(bytes).is_empty()
    }

    /// Redacts every string in a JSON value, object keys included, before
    /// it is serialised, percent-encoded secrets too. Redacting serialised
    /// JSON would miss a secret that JSON escaping changed, and could break
    /// the document's syntax.
    pub fn redact_value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.redact_encoded(text)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|item| self.redact_value(item)).collect())
            }
            Value::Object(map) => {
                Value::Object(with_distinct_keys(map.iter().map(|(key, item)| {
                    (self.redact_encoded(key), self.redact_value(item))
                })))
            }
            other => other.clone(),
        }
    }

    /// Whether any part of a JSON value holds a registered secret or a
    /// JWT-shaped run: strings, object keys, and the text of numbers,
    /// booleans and nulls.
    pub fn recognises_value(&self, value: &Value) -> bool {
        match value {
            Value::String(text) => self.recognises(text),
            Value::Array(items) => items.iter().any(|item| self.recognises_value(item)),
            Value::Object(map) => map
                .iter()
                .any(|(key, item)| self.recognises(key) || self.recognises_value(item)),
            Value::Number(number) => self.recognises(&number.to_string()),
            Value::Bool(flag) => self.recognises(if *flag { "true" } else { "false" }),
            Value::Null => self.recognises("null"),
        }
    }

    /// Replaces every registered secret and every JWT-shaped run. Matches
    /// are found on the original bytes and overlapping or adjacent matches
    /// are merged, so two secrets that share bytes are both removed whole.
    pub fn redact_bytes(&self, bytes: &[u8]) -> Vec<u8> {
        replace(bytes, &self.spans(bytes))
    }

    /// `redact`, and the same for a registered secret with any of its bytes
    /// percent-encoded, once or several times over. The rest of the text
    /// stays exactly as it was written.
    pub fn redact_encoded(&self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut spans = self.spans(bytes);
        if bytes.contains(&b'%') {
            let secrets = self.read_secrets();
            for (start, first) in bytes.iter().enumerate() {
                let escaped = escape(bytes, start).map(|(byte, _)| byte);
                let other = escaped.filter(|byte| byte != first);
                for first in [Some(*first), other].into_iter().flatten() {
                    for secret in secrets.starting_with(first) {
                        spans.extend(encoded_match(bytes, start, secret).map(|end| (start, end)));
                    }
                }
            }
        }
        String::from_utf8_lossy(&replace(bytes, &merged(spans))).into_owned()
    }

    /// Every match, sorted, with overlapping and adjacent spans merged.
    fn spans(&self, bytes: &[u8]) -> Vec<(usize, usize)> {
        let mut spans = jwt_spans(bytes);
        spans.extend(self.read_secrets().occurrences(bytes));
        merged(spans)
    }

    /// Where the undecided tail of `bytes` begins: the earliest position
    /// from which the text could still become a match once more bytes
    /// arrive. That is the start of a registered secret's prefix or of a
    /// JWT that reaches the end, pulled back to the start of any match
    /// that runs into it. Text before this point can be written safely.
    fn hold_point(&self, bytes: &[u8]) -> usize {
        let length = bytes.len();
        let mut hold = jwt_open_start(bytes);
        for secret in self.read_secrets().iter() {
            for prefix in (1..secret.len().min(length + 1)).rev() {
                if bytes.ends_with(&secret[..prefix]) {
                    hold = hold.min(length - prefix);
                    break;
                }
            }
        }
        for (start, end) in self.spans(bytes).into_iter().rev() {
            if start < hold && end > hold {
                hold = start;
            }
        }
        hold
    }

    fn read_secrets(&self) -> std::sync::RwLockReadGuard<'_, Secrets> {
        self.secrets
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// `spans` sorted, with overlapping and adjacent ones joined.
fn merged(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// `bytes` with `REDACTED` in place of each of the merged `spans`.
fn replace(bytes: &[u8], spans: &[(usize, usize)]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut position = 0;
    for (start, end) in spans {
        output.extend_from_slice(&bytes[position..*start]);
        output.extend_from_slice(REDACTED.as_bytes());
        position = *end;
    }
    output.extend_from_slice(&bytes[position..]);
    output
}

/// Where `secret` ends in `text` when it begins at `start`, each of its bytes
/// written as itself or percent-encoded; the furthest end, if there are
/// several. An escape may be encoded again, so `-` is also `%2D`, `%252D` and
/// so on. Encoders leave letters and digits alone, so an escape whose own
/// digits are encoded (`%25%32%44`) is not looked for. The text is compared with the secret
/// and never decoded as a whole: that would have to guess which `%` begins
/// an escape.
fn encoded_match(text: &[u8], start: usize, secret: &[u8]) -> Option<usize> {
    let first = *secret.first()?;
    if text[start] != first && text[start] != b'%' {
        return None;
    }
    // Only a `%` in the secret can be read in more than one way.
    let mut pending = vec![(start, 0)];
    let mut furthest = None;
    while let Some((mut at, mut matched)) = pending.pop() {
        loop {
            let Some(wanted) = secret.get(matched) else {
                furthest = furthest.max(Some(at));
                break;
            };
            matched += 1;
            if text.get(at) == Some(wanted) {
                if *wanted == b'%' {
                    let mut end = at + 1;
                    while text[end..].starts_with(b"25") {
                        end += 2;
                        pending.push((end, matched));
                    }
                }
                at += 1;
            } else if let Some(end) = escape_of(*wanted, text, at) {
                at = end;
            } else {
                break;
            }
        }
    }
    furthest
}

/// Where the escape at `at` ends, if there is one and it stands for `wanted`.
fn escape_of(wanted: u8, text: &[u8], at: usize) -> Option<usize> {
    let (byte, end) = escape(text, at)?;
    (byte == wanted).then_some(end)
}

/// The byte that the escape at `at` stands for, and where the escape ends.
fn escape(text: &[u8], at: usize) -> Option<(u8, usize)> {
    if text.get(at) != Some(&b'%') {
        return None;
    }
    let mut digits = at + 1;
    while text[digits..].starts_with(b"25") {
        digits += 2;
    }
    let hex = |index: usize| {
        text.get(index)
            .and_then(|byte| (*byte as char).to_digit(16))
    };
    let byte = hex(digits)? * 16 + hex(digits + 1)?;
    Some((u8::try_from(byte).ok()?, digits + 2))
}

fn is_jwt_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn skip_jwt_bytes(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|byte| !is_jwt_byte(*byte))
        .map_or(bytes.len(), |offset| from + offset)
}

/// The leftmost, longest matches of
/// `eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*`. The character class
/// excludes `.`, so a greedy scan gives the same matches as the regular
/// expression.
fn jwt_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    while start + 3 <= bytes.len() {
        if &bytes[start..start + 3] != b"eyJ" {
            start += 1;
            continue;
        }
        match jwt_end(bytes, start + 3) {
            Some(end) => {
                spans.push((start, end));
                start = end;
            }
            None => start += 1,
        }
    }
    spans
}

fn jwt_end(bytes: &[u8], after_prefix: usize) -> Option<usize> {
    let header_end = skip_jwt_bytes(bytes, after_prefix);
    if header_end == after_prefix || bytes.get(header_end) != Some(&b'.') {
        return None;
    }
    let payload_start = header_end + 1;
    let payload_end = skip_jwt_bytes(bytes, payload_start);
    if payload_end == payload_start || bytes.get(payload_end) != Some(&b'.') {
        return None;
    }
    Some(skip_jwt_bytes(bytes, payload_end + 1))
}

/// The start of a JWT that reaches the end of `bytes` and could still
/// grow, or of a partial `eyJ` prefix at the end; `bytes.len()` when there
/// is none.
fn jwt_open_start(bytes: &[u8]) -> usize {
    let tail = bytes
        .iter()
        .rposition(|byte| !(is_jwt_byte(*byte) || *byte == b'.'))
        .map_or(0, |position| position + 1);
    (tail..bytes.len())
        .find(|start| is_open_jwt(&bytes[*start..]))
        .unwrap_or(bytes.len())
}

/// Whether `text` is a prefix of some JWT match that could continue.
fn is_open_jwt(text: &[u8]) -> bool {
    if text.len() < 3 {
        return !text.is_empty() && b"eyJ".starts_with(text);
    }
    if &text[..3] != b"eyJ" {
        return false;
    }
    let mut dots = 0;
    let mut since_dot = 0;
    for byte in &text[3..] {
        if *byte == b'.' {
            // Each of the first two parts needs at least one character.
            if dots == 2 || since_dot == 0 {
                return false;
            }
            dots += 1;
            since_dot = 0;
        } else {
            since_dot += 1;
        }
    }
    true
}

/// A writer that redacts everything written through it before passing it
/// on. It holds bytes back until a line ends, so a secret split across two
/// `write` calls is still found. Neither secrets nor the JWT pattern span a
/// line break; a multi-line secret is registered line by line.
///
/// `flush` writes a partial line only up to the point where a match could
/// still begin, and keeps that tail for the next write. `finish` ends the
/// stream: it redacts and writes everything held. Call `finish` once at the
/// end and check its result; dropping the writer finishes it but discards
/// any error.
pub struct RedactingWriter {
    inner: Box<dyn Write + Send>,
    redactor: Arc<Redactor>,
    pending: Vec<u8>,
    failed: bool,
}

impl fmt::Debug for RedactingWriter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactingWriter")
            .field("pending_bytes", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl RedactingWriter {
    pub fn new(inner: Box<dyn Write + Send>, redactor: Arc<Redactor>) -> Self {
        Self {
            inner,
            redactor,
            pending: Vec::new(),
            failed: false,
        }
    }

    fn write_complete_lines(&mut self) -> io::Result<()> {
        if let Some(last_newline) = self.pending.iter().rposition(|byte| *byte == b'\n') {
            let rest = self.pending.split_off(last_newline + 1);
            let lines = std::mem::replace(&mut self.pending, rest);
            let redacted = self.redactor.redact_bytes(&lines);
            self.pass_on(&redacted)?;
        }
        Ok(())
    }
}

impl Write for RedactingWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buffer);
        self.write_complete_lines()?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let hold = self.redactor.hold_point(&self.pending);
        if hold > 0 {
            let tail = self.pending.split_off(hold);
            let ready = std::mem::replace(&mut self.pending, tail);
            let redacted = self.redactor.redact_bytes(&ready);
            self.pass_on(&redacted)?;
        }
        self.flush_inner()
    }
}

impl RedactingWriter {
    /// Whether the underlying stream has refused a write or a flush.
    pub fn has_failed(&self) -> bool {
        self.failed
    }

    fn pass_on(&mut self, bytes: &[u8]) -> io::Result<()> {
        let result = self.inner.write_all(bytes);
        self.failed |= result.is_err();
        result
    }

    fn flush_inner(&mut self) -> io::Result<()> {
        let result = self.inner.flush();
        self.failed |= result.is_err();
        result
    }

    /// Ends the stream: redacts and writes every held byte, then flushes.
    pub fn finish(&mut self) -> io::Result<()> {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            let redacted = self.redactor.redact_bytes(&rest);
            self.pass_on(&redacted)?;
        }
        self.flush_inner()
    }
}

impl Drop for RedactingWriter {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// What stands in place of a part of a URL that is not shown.
pub const REDACTED_PART: &str = "REDACTED";

/// What `urls_in_text` writes in place of a URL that does not parse, or that
/// it cannot make safe.
pub const UNREADABLE_URL: &str = "[unreadable URL]";

/// A message that came from outside, or quotes something that did, made safe
/// to show: addresses are cut to what is harmless, then secrets removed in
/// every encoding.
pub fn message_for_people(text: &str, redactor: &Redactor) -> String {
    redactor.redact_encoded(&urls_in_text(text, redactor))
}

/// `text` with every URL in it cut to its scheme, host and path. User
/// information goes, a path segment that holds a registered secret becomes
/// `REDACTED`, and everything from the first `?` or `#` to the next
/// whitespace becomes `?REDACTED`: the signature of a content link or a
/// trigger address is in its query. Free text gives no reliable end to a URL
/// (quotes, brackets and a second URL can all run on from it), so no part of
/// a query is kept. A URL with nothing to remove stays exactly as it was
/// written.
pub fn urls_in_text(text: &str, redactor: &Redactor) -> String {
    let lower = text.to_ascii_lowercase();
    let mut output = String::with_capacity(text.len());
    let mut position = 0;
    while let Some(found) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| lower[position..].find(scheme))
        .min()
    {
        let start = position + found;
        let rest = &text[start..];
        let token = rest
            .find(char::is_whitespace)
            .map_or(rest, |end| &rest[..end]);
        output.push_str(&text[position..start]);
        // Another URL can follow without a space. In a query, it goes with
        // the query.
        let path_end = token.find(['?', '#']).unwrap_or(token.len());
        let next = lower[start + 1..start + path_end.max(1)]
            .match_indices("http")
            .map(|(found, _)| found + 1)
            .find(|found| {
                let rest = &lower[start + found..start + path_end];
                rest.starts_with("https://") || rest.starts_with("http://")
            });
        let token = next.map_or(token, |next| &token[..next]);
        let cut = token.find(['?', '#']);
        let prefix = cut.map_or(token, |cut| &token[..cut]);
        match ::url::Url::parse(prefix) {
            Ok(parsed) if is_harmless(prefix, &parsed, redactor) => output.push_str(prefix),
            Ok(parsed) => {
                // Putting the path in order can bring a secret together
                // that no single segment holds.
                let clean = scheme_host_and_path(&parsed, redactor);
                if redactor.redact_encoded(&clean) != clean
                    || recognised_when_decoded(&clean, redactor)
                {
                    output.push_str(UNREADABLE_URL);
                } else {
                    output.push_str(&clean);
                }
            }
            Err(_) => output.push_str(UNREADABLE_URL),
        }
        if cut.is_some() {
            output.push('?');
            output.push_str(REDACTED_PART);
        }
        // The scheme alone is at least seven bytes, so this always moves.
        position = start + token.len().max(1);
    }
    output.push_str(&text[position..]);
    output
}

/// `value` without user information, query and fragment. The segments of the
/// path are compared with the registered secrets decoded, before they are
/// encoded again: a secret holding `+` or `/` would otherwise pass as `%2B`
/// or `%2F`.
fn scheme_host_and_path(value: &::url::Url, redactor: &Redactor) -> String {
    let mut clean = value.clone();
    // Both fail only for URLs that cannot hold credentials, which then
    // have none to remove.
    let _ = clean.set_username("");
    let _ = clean.set_password(None);
    clean.set_query(None);
    clean.set_fragment(None);
    let segments: Vec<String> = value
        .path_segments()
        .into_iter()
        .flatten()
        .map(|segment| {
            if recognised_when_decoded(segment, redactor) {
                REDACTED_PART.to_owned()
            } else {
                percent_decode(segment)
            }
        })
        .collect();
    if let Ok(mut path) = clean.path_segments_mut() {
        path.clear().extend(&segments);
    }
    clean.to_string()
}

/// Whether `text`, which parsed as `parsed`, has no user information and no
/// registered secret. `scheme_host_and_path` would still rewrite it, by
/// adding a final slash or changing its escapes, and text must not change
/// unless something was removed from it.
fn is_harmless(text: &str, parsed: &::url::Url, redactor: &Redactor) -> bool {
    parsed.username().is_empty()
        && parsed.password().is_none()
        && redactor.redact_encoded(text) == text
        && redactor.redact_encoded(parsed.as_str()) == parsed.as_str()
        // An encoded JWT is registered nowhere, and an escape can have its
        // own digits encoded. Neither is found without decoding.
        && !recognised_when_decoded(text, redactor)
        && !recognised_when_decoded(parsed.as_str(), redactor)
}

/// An object from redacted entries. Two keys can redact to one: the later
/// ones get " (2)", " (3)" and so on, so that no value is lost.
pub fn with_distinct_keys(
    entries: impl Iterator<Item = (String, serde_json::Value)>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (shown, item) in entries {
        let mut unique = shown.clone();
        let mut copy = 1;
        while out.contains_key(&unique) {
            copy += 1;
            unique = format!("{shown} ({copy})");
        }
        out.insert(unique, item);
    }
    out
}

/// Whether `text` holds a secret as it is, or after any number of rounds of
/// percent-decoding. Text that is still encoded after `ROUNDS` of them counts
/// as holding one: no honest address is.
fn recognised_when_decoded(text: &str, redactor: &Redactor) -> bool {
    const ROUNDS: usize = 8;
    let mut text = text.to_owned();
    for _ in 0..ROUNDS {
        if redactor.recognises(&text) || redactor.redact_encoded(&text) != text {
            return true;
        }
        let decoded = percent_decode(&text);
        if decoded == text {
            return false;
        }
        text = decoded;
    }
    true
}

/// Percent-decodes `text`, keeping any byte sequence that is not valid
/// UTF-8 as replacement characters.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |byte: u8| (byte as char).to_digit(16);
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    // Built at run time so that no JWT-shaped literal sits in the source.
    fn jwt() -> String {
        [
            "eyJ",
            "hbGciOiJub25lIn0",
            ".",
            "eyJzdWIiOiJ4In0",
            ".",
            "c2ln",
        ]
        .concat()
    }

    #[test]
    fn a_registered_secret_is_replaced_everywhere() {
        let redactor = Redactor::new();
        redactor.register("canary-refresh-0001");
        assert_eq!(
            redactor.redact("a canary-refresh-0001 b canary-refresh-0001"),
            "a [redacted] b [redacted]"
        );
        assert_eq!(redactor.redact("nothing secret"), "nothing secret");
    }

    #[test]
    fn a_superseded_secret_stays_registered() {
        let redactor = Redactor::new();
        redactor.register("canary-refresh-old");
        redactor.register("canary-refresh-new");
        assert_eq!(
            redactor.redact("canary-refresh-old canary-refresh-new"),
            "[redacted] [redacted]"
        );
        assert_eq!(redactor.secret_count(), 2);
        redactor.register("canary-refresh-old");
        assert_eq!(redactor.secret_count(), 2);
    }

    #[test]
    fn an_empty_secret_is_ignored() {
        let redactor = Redactor::new();
        redactor.register("");
        assert_eq!(redactor.secret_count(), 0);
        assert_eq!(redactor.redact("text"), "text");
    }

    #[test]
    fn json_web_tokens_are_replaced_without_registration() {
        let redactor = Redactor::new();
        let token = jwt();
        assert_eq!(
            redactor.redact(&format!("Bearer {token} trailing")),
            "Bearer [redacted] trailing"
        );
        assert_eq!(redactor.redact(&format!("\"{token}\",")), "\"[redacted]\",");
        // The pattern has no leading boundary, as in the regular expression.
        assert_eq!(redactor.redact(&format!("x{token}")), "x[redacted]");
    }

    #[test]
    fn the_signature_part_of_a_jwt_may_be_empty() {
        let redactor = Redactor::new();
        assert_eq!(
            redactor.redact(&["eyJ", "abc.", "def.", " after"].concat()),
            "[redacted] after"
        );
    }

    #[test]
    fn text_that_only_starts_like_a_jwt_is_kept() {
        let redactor = Redactor::new();
        for text in [
            "eyJ",
            "eyJ.",
            "eyJabc",
            "eyJabc.",
            "eyJabc.def",
            "eyJabc..def",
            "eyJ.abc.def",
            "eyj-abc.def.ghi",
        ] {
            assert_eq!(redactor.redact(text), text, "{text}");
        }
    }

    #[test]
    fn two_jwts_side_by_side_are_both_replaced() {
        let redactor = Redactor::new();
        let token = jwt();
        assert_eq!(
            redactor.redact(&format!("{token} {token}")),
            "[redacted] [redacted]"
        );
    }

    #[test]
    fn a_signature_is_known_as_it_is_written_and_decoded() {
        let redactor = Redactor::new();
        let address = format!(
            "https://content.contoso.example/a?se=1&{}=canary%2Bone#part",
            "Sig"
        );
        redactor.register_signatures(&address);
        for told in ["canary%2Bone", "canary+one"] {
            assert_eq!(redactor.redact(told), REDACTED, "{told}");
        }
        for told in ["canary%252Bone", "%63anary+one", "%2563anary%2bone"] {
            assert_eq!(redactor.redact_encoded(told), REDACTED, "{told}");
        }
        assert_eq!(redactor.redact_encoded("se=1"), "se=1");
    }

    #[test]
    fn overlapping_secrets_are_removed_whole() {
        let redactor = Redactor::new();
        redactor.register("abcdef");
        redactor.register("defghi");
        assert_eq!(redactor.redact("xx abcdefghi yy"), "xx [redacted] yy");
        redactor.register("cd");
        assert_eq!(redactor.redact("abcdef cd"), "[redacted] [redacted]");
    }

    #[test]
    fn non_ascii_text_around_a_secret_survives() {
        let redactor = Redactor::new();
        redactor.register("sécret-1");
        assert_eq!(
            redactor.redact("Zoë sécret-1 王小明"),
            "Zoë [redacted] 王小明"
        );
    }

    #[test]
    fn a_multi_line_secret_is_redacted_line_by_line_too() {
        let redactor = Redactor::new();
        redactor.register("first-line-secret\nsecond-line-secret");
        assert_eq!(redactor.redact("second-line-secret"), "[redacted]");
    }

    #[test]
    fn the_debug_form_shows_no_secret() {
        let redactor = Redactor::new();
        redactor.register("canary-access-0001");
        let shown = format!("{redactor:?}");
        assert!(!shown.contains("canary"), "{shown}");
        assert!(shown.contains("secrets: 1"), "{shown}");
    }

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Shared {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    #[test]
    fn the_writer_finds_a_secret_split_across_writes() {
        let redactor = Arc::new(Redactor::new());
        redactor.register("canary-download-0001");
        let sink = Shared::default();
        let mut writer = RedactingWriter::new(Box::new(sink.clone()), redactor);
        writer.write_all(b"token canary-down").unwrap();
        assert_eq!(sink.text(), "", "a partial line is held back");
        writer.write_all(b"load-0001 end\nnext ").unwrap();
        assert_eq!(sink.text(), "token [redacted] end\n");
        writer.write_all(b"canary-download-0001").unwrap();
        writer.finish().unwrap();
        assert_eq!(sink.text(), "token [redacted] end\nnext [redacted]");
    }

    fn writer_with(secrets: &[&str]) -> (RedactingWriter, Shared) {
        let redactor = Arc::new(Redactor::new());
        for secret in secrets {
            redactor.register(secret);
        }
        let sink = Shared::default();
        (RedactingWriter::new(Box::new(sink.clone()), redactor), sink)
    }

    #[test]
    fn a_flush_inside_a_secret_holds_back_its_start() {
        let (mut writer, sink) = writer_with(&["canary-download-0001"]);
        writer.write_all(b"a canary-dow").unwrap();
        writer.flush().unwrap();
        assert_eq!(sink.text(), "a ");
        writer.write_all(b"nload-0001 z").unwrap();
        writer.flush().unwrap();
        writer.finish().unwrap();
        assert_eq!(sink.text(), "a [redacted] z");
    }

    #[test]
    fn a_flush_inside_a_jwt_holds_back_its_start() {
        let token = jwt();
        for split in [
            1,
            2,
            3,
            8,
            token.find('.').unwrap() + 1,
            token.len() - 2,
            token.len(),
        ] {
            let (mut writer, sink) = writer_with(&[]);
            write!(writer, "x {}", &token[..split]).unwrap();
            writer.flush().unwrap();
            assert_eq!(sink.text(), "x ", "split at {split}");
            write!(writer, "{} y", &token[split..]).unwrap();
            writer.flush().unwrap();
            writer.finish().unwrap();
            assert_eq!(sink.text(), "x [redacted] y", "split at {split}");
        }
    }

    #[test]
    fn a_flush_across_the_lines_of_a_multi_line_secret_still_redacts() {
        let (mut writer, sink) = writer_with(&["line-one-secret\nline-two-secret"]);
        writer.write_all(b"line-one-se").unwrap();
        writer.flush().unwrap();
        writer.write_all(b"cret\nline-two").unwrap();
        writer.flush().unwrap();
        writer.write_all(b"-secret\n").unwrap();
        writer.finish().unwrap();
        assert_eq!(sink.text(), "[redacted]\n[redacted]\n");
    }

    #[test]
    fn a_flush_writes_text_that_cannot_start_a_match() {
        let (mut writer, sink) = writer_with(&["canary-0001"]);
        writer.write_all(b"progress 5% ok").unwrap();
        writer.flush().unwrap();
        assert_eq!(sink.text(), "progress 5% ok");
        writer.write_all(b" canary-0001").unwrap();
        writer.flush().unwrap();
        assert_eq!(sink.text(), "progress 5% ok [redacted]");
    }

    #[test]
    fn json_values_are_redacted_before_serialisation() {
        let redactor = Redactor::new();
        // JSON escaping changes these characters, so byte-level redaction of
        // the serialised text would not find the secret.
        redactor.register("se\"cr\\et-0001");
        let value = serde_json::json!({
            "token": "before se\"cr\\et-0001 after",
            "se\"cr\\et-0001": [1, {"nested": jwt()}],
        });
        let serialised = serde_json::to_string(&value).unwrap();
        assert_eq!(redactor.redact(&serialised).matches(REDACTED).count(), 1);
        let safe = redactor.redact_value(&value);
        let text = serde_json::to_string(&safe).unwrap();
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["token"], "before [redacted] after");
        assert_eq!(parsed[REDACTED][1]["nested"], REDACTED);
        assert!(!redactor.recognises_value(&safe));
        assert!(redactor.recognises_value(&value));
        assert!(redactor.recognises(&jwt()));
        let numeric = Redactor::new();
        numeric.register("4815162");
        assert!(numeric.recognises_bytes(br#"{"n":4815162}"#));
        assert!(numeric.recognises_value(&serde_json::json!({"n": 4815162})));
        assert!(!numeric.recognises_value(&serde_json::json!({"n": 4815163})));
        assert!(!redactor.recognises("plain"));
    }

    #[test]
    fn the_writer_flushes_a_partial_line_when_dropped() {
        let redactor = Arc::new(Redactor::new());
        let sink = Shared::default();
        let token = jwt();
        {
            let mut writer = RedactingWriter::new(Box::new(sink.clone()), redactor);
            write!(writer, "no newline {token}").unwrap();
        }
        assert_eq!(sink.text(), "no newline [redacted]");
    }

    #[test]
    fn a_secret_registered_after_writer_creation_is_still_redacted() {
        let redactor = Arc::new(Redactor::new());
        let sink = Shared::default();
        let mut writer = RedactingWriter::new(Box::new(sink.clone()), redactor.clone());
        redactor.register("canary-access-0002");
        writeln!(writer, "canary-access-0002").unwrap();
        assert_eq!(sink.text(), "[redacted]\n");
    }

    #[test]
    fn an_encoded_secret_goes_and_the_text_around_it_stays() {
        let redactor = Redactor::new();
        redactor.register("a+b/c-secret-0001");
        redactor.register("cafe-0001");
        redactor.register("x%2Dsecret-0002");
        redactor.register("secret-0003%25");
        for (text, shown) in [
            ("a%2Bb%2fc-secret-0001", "[redacted]"),
            ("/r?k=a%2Bb/c%2Dsecret-0001&n=%41", "/r?k=[redacted]&n=%41"),
            ("é a%252Bb%252Fc-secret-0001 %C3%A9", "é [redacted] %C3%A9"),
            (
                "a+b/c-secret-0001, a%2Bb/c-secret-0001",
                "[redacted], [redacted]",
            ),
            ("100% of a%2Bb, 5%", "100% of a%2Bb, 5%"),
            // `%a+` and `%ca` look like the start of an escape.
            ("100%a%2Bb/c-secret-0001%", "100%[redacted]%"),
            ("100%cafe-0001 %cafe%2D0001", "100%[redacted] %[redacted]"),
            // A registered secret can hold escapes of its own.
            ("x%2Dsecret%2D0002", "[redacted]"),
            ("x%252Dsecret-0002", "[redacted]"),
            ("secret-0003%2525", "[redacted]"),
        ] {
            assert_eq!(redactor.redact_encoded(text), shown, "{text}");
        }
        // Neither the time nor the matches grow with the depth of encoding.
        let deep = format!("%{}{}", "25".repeat(200_000), " %252".repeat(100_000));
        assert_eq!(redactor.redact_encoded(&deep), deep);

        let keys = serde_json::json!({"cafe%2D0001": 1, "cafe%2d0001": 2});
        assert_eq!(
            redactor.redact_value(&keys),
            serde_json::json!({"[redacted]": 1, "[redacted] (2)": 2})
        );
        let keys = serde_json::json!({"cafe-0001": 1, "a+b/c-secret-0001": 2});
        let shown = redactor.redact_value(&keys);
        let mut values: Vec<_> = shown.as_object().unwrap().values().collect();
        values.sort_by_key(|value| value.as_u64());
        assert_eq!(values, [1, 2]);
    }

    #[test]
    fn a_url_loses_its_whole_query_and_fragment() {
        let redactor = Redactor::new();
        // An address the parser refuses, joined at run time so that the
        // public-data lint does not read it.
        let broken = ["https://", "[bad?token=canary-token-0001"].concat();
        let text = format!(
            "From https://contoso.example/a/b?api-version=1&sig=canary-sig-0001. Or \
             \"HTTP://contoso.example/y#code=canary-code-0001\", or {broken} now"
        );
        assert_eq!(
            urls_in_text(&text, &redactor),
            "From https://contoso.example/a/b?REDACTED Or \
             \"HTTP://contoso.example/y?REDACTED or [unreadable URL]?REDACTED now"
        );
        for text in [
            "https://one.example/x?a=1&sig=canary-sig-0002",
            "see 'https://one.example/a\"b(c)?sig=canary-sig-0003'.",
            // Two URLs run together, with no space between them.
            "[\"https://one.example/x?a=1\",\"https://two.example/y?sig=canary-sig-0004\"]",
            "https://one.example/x?a=1https://two.example/y?sig=canary-sig-0005",
            "https://one.example/xhttps://two.example/y?sig=canary-sig-0006",
            "https://one.example/x#https://two.example/y?sig=canary-sig-0007",
        ] {
            let once = urls_in_text(text, &redactor);
            assert!(!once.contains("canary"), "{text}: {once}");
            assert_eq!(urls_in_text(&once, &redactor), once, "{text}");
        }
        assert_eq!(
            urls_in_text("no address here", &redactor),
            "no address here"
        );
    }

    #[test]
    fn a_url_loses_user_information_and_secret_path_segments() {
        let redactor = Redactor::new();
        redactor.register("canary+slash/0001");
        // Joined at run time so that the public-data lint does not read the
        // user information as an address.
        let text = format!(
            "see https:{}{}{} and https://one.example/x/canary%2Bslash%2F0001/z?sig=value now",
            "//user:canary-pass-0002", '@', "api.flow.microsoft.com/y"
        );
        assert_eq!(
            urls_in_text(&text, &redactor),
            "see https://api.flow.microsoft.com/y and https://one.example/x/REDACTED/z?REDACTED now"
        );
    }

    #[test]
    fn a_url_with_nothing_to_remove_stays_as_written() {
        let redactor = Redactor::new();
        redactor.register("a-registered/secret-0001");
        for text in [
            "https://Contoso.example",
            "https://contoso.example/a%2C%20%28b%29",
            "see https://contoso.example/.",
            "an address, e.g. \"https://contoso.example/\"",
        ] {
            assert_eq!(urls_in_text(text, &redactor), text);
        }
        // The secret shows only in the address as it is parsed.
        let address = "https://contoso.example/a-registered/x/../secret%2D0001";
        assert_eq!(urls_in_text(address, &redactor), UNREADABLE_URL);
        // Encoded twice, which the public-data lint refuses in one piece.
        let address = address.replace("%2D", &format!("%{}", "252D"));
        assert_eq!(urls_in_text(&address, &redactor), UNREADABLE_URL);
    }

    #[test]
    fn an_encoded_jwt_that_nobody_registered_leaves_a_url() {
        for dot in ["%2E", "%252E"] {
            let address = format!("https://contoso.example/a/{}/b", jwt().replace('.', dot));
            assert_eq!(
                urls_in_text(&address, &Redactor::new()),
                "https://contoso.example/a/REDACTED/b"
            );
        }
    }

    #[test]
    fn a_secret_whose_escapes_are_themselves_encoded_leaves_a_url() {
        let redactor = Redactor::new();
        redactor.register("secret-0001");
        // In parts, because the public-data lint refuses it in one piece.
        let address = ["https://contoso.example/a/secret", "%25", "%32%44", "0001"].concat();
        assert_eq!(
            urls_in_text(&address, &redactor),
            "https://contoso.example/a/REDACTED"
        );
        // A secret that itself looks encoded shows only half way through.
        redactor.register("key%2Dtail");
        redactor.register("x%2Dsecret-0002");
        for secret in [
            ["key", "%25", "%32%44", "tail"],
            ["x%2D", "secret", "%2D", "0002"],
        ] {
            let address = format!("https://contoso.example/a/{}", secret.concat());
            assert_eq!(
                urls_in_text(&address, &redactor),
                "https://contoso.example/a/REDACTED"
            );
        }
    }

    #[test]
    fn a_url_encoded_beyond_reason_is_not_shown() {
        let address = ["https://contoso.example/a", "%", &"25".repeat(50_000), "20"].concat();
        let shown = urls_in_text(&address, &Redactor::new());
        assert!(shown.len() < 100, "{}", shown.len());
    }
}
