//! A flow's definition as it is stored: read, kept in an envelope, compared,
//! and looked through for secrets (`docs/SPEC.md` sections 4.9 and 7.5).
//!
//! Nothing here converts one service's form into the other's, and nothing is
//! removed.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::Deserializer;
use serde_json::{json, Map, Number, Value};

use crate::commands::Session;
use crate::credential::ResourceName;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, Surface};
use crate::ids::{FlowName, FlowRef, Guid, WorkflowId};
use crate::redact::Redactor;
use crate::routes::{Request, Route, FLOW, WORKFLOW};
use crate::token::Resource;

/// The form of the envelope. Another form gets another number.
pub const FORMAT: &str = "paflow.definition/1";

/// One flow and the answer that holds its definition.
pub struct Definition {
    pub flow: Flow,
    pub surface: Surface,
    route: &'static Route,
    tenant: Guid,
    /// The keys and the ids of where it was read.
    place: Vec<(&'static str, String)>,
    /// The service's answer, unchanged.
    pub raw: Vec<u8>,
}

/// Reads the flow that `reference` stands for, and then its definition from
/// the surface the reference is native to, or `source`.
pub async fn read(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
    source: Option<Surface>,
) -> Result<Definition> {
    let transport = &session.transport;
    // A name would be looked for on any of the three, and one of them has no
    // definition to give.
    let by_name = source.is_none() && matches!(reference, FlowRef::Name(_));
    if by_name && Surface::choose(&session.credential, place)? == Surface::Ppapi {
        return Err(PaflowError::SignInNeeded {
            name: ResourceName::FlowService,
            state: session.credential.state(ResourceName::FlowService),
        });
    }
    let found = flow::find(session, place, reference, source).await?;
    ordinary(&found)?;
    let on_service = found.seen_on.contains(&Surface::Service);
    let (surface, route) = match on_service {
        true => (Surface::Service, &FLOW),
        false => (Surface::Dataverse, &WORKFLOW),
    };
    let row = found.workflow.as_ref().map(WorkflowId::as_str);
    let id = row
        .or(found.service.as_ref().map(FlowName::as_str))
        .ok_or(PaflowError::FlowNotFound)?;
    let (request, at) = match surface {
        Surface::Service => {
            let environment = place.environment(surface)?.id.as_str();
            let ids = [environment, id];
            let request = Request::new(transport.cloud(), route, Resource::FlowService, &ids, &[])?;
            (request, vec![("environment", environment.to_owned())])
        }
        _ => {
            let organisation = place.organisation(transport).await?;
            let columns = format!("{},clientdata", flow::COLUMNS);
            let resource = Resource::Dataverse(organisation.host);
            let query = [("$select", columns.as_str())];
            let request = Request::new(transport.cloud(), route, resource, &[id], &query)?;
            // An environment can be given another database, so both count.
            let mut at = vec![(
                "organisation",
                organisation.organisation_id.as_str().to_owned(),
            )];
            if let Some(environment) = organisation.environment {
                at.push(("environment", environment.as_str().to_owned()));
            }
            (request, at)
        }
    };
    let (record, raw) = transport.get_with_bytes(&request).await?;
    flow::hide(transport, &record);
    // The state and the name are those of the very answer that is kept.
    let now = match surface {
        Surface::Dataverse => flow::cloud_flow(&record)?,
        _ => Flow::read(surface, &record)?,
    };
    ordinary(&now)?;
    // Without a row, only the name can tell.
    let named = now.workflow.is_some() || now.service == found.service;
    if now.workflow != found.workflow || !named {
        return Err(PaflowError::message(
            "the service answered with another flow than the one asked for",
        ));
    }
    Ok(Definition {
        flow: Flow {
            seen_on: vec![surface],
            // The name repeats what was asked with.
            service: found.service,
            unique: now.unique.or(found.unique),
            resource: now.resource.or(found.resource),
            ..now
        },
        surface,
        route,
        tenant: session.credential.tenant_id.clone(),
        place: at,
        raw,
    })
}

fn ordinary(flow: &Flow) -> Result<()> {
    match flow.other_kind() {
        None => Ok(()),
        Some(_) => Err(PaflowError::message(
            "that is not an ordinary cloud flow but one of another kind, such as Copilot \
             Studio's, and this tool does not export those",
        )),
    }
}

impl Definition {
    /// Of an answer that was read and checked already.
    pub fn of(
        flow: Flow,
        (surface, route): (Surface, &'static Route),
        tenant: Guid,
        place: Vec<(&'static str, String)>,
        raw: Vec<u8>,
    ) -> Self {
        Self {
            flow,
            surface,
            route,
            tenant,
            place,
            raw,
        }
    }

    /// What the surface stored, decoded and otherwise untouched (R-22).
    pub fn content(&self) -> Result<Value> {
        content(self.surface, &self.raw)
    }

    pub fn envelope(&self, read_at: &str) -> Result<Value> {
        let mut envelope = json!({
            "format": FORMAT,
            "read_at": read_at,
            "tenant": self.tenant,
            "source": { "surface": self.surface.name().as_str(), "route": self.route.name },
            "ids": self.flow.document()["ids"],
            "name": self.flow.name,
            "state": self.flow.state,
            "content": self.content()?,
        });
        for (place, id) in &self.place {
            envelope[*place] = json!(id);
        }
        Ok(envelope)
    }
}

/// What `surface` stored of a flow, from its answer. Damage, two fields of one
/// name and a missing definition are errors.
pub fn content(surface: Surface, raw: &[u8]) -> Result<Value> {
    let record = strict(raw)?;
    let missing = || PaflowError::message("the service's answer holds no definition");
    let content = match surface {
        Surface::Service => record.get("properties").cloned().ok_or_else(missing)?,
        _ => strict(
            record["clientdata"]
                .as_str()
                .ok_or_else(missing)?
                .as_bytes(),
        )?,
    };
    let definition = match surface {
        Surface::Service => content.get("definition"),
        _ => content.pointer("/properties/definition"),
    };
    match definition {
        Some(Value::Object(_)) => Ok(content),
        _ => Err(missing()),
    }
}

/// A saved envelope of a form that this version knows.
pub struct Saved {
    envelope: Value,
    pub surface: Surface,
}

impl Saved {
    pub fn parse(text: &[u8]) -> Result<Self> {
        let unknown = || {
            PaflowError::message(
                "that file is not a definition that 'paflow flow definition' saved without --raw, \
                 or another version of paflow saved it",
            )
        };
        let envelope = strict(text).map_err(|error| error.context("reading the saved file"))?;
        if envelope["format"] != FORMAT || !envelope["content"].is_object() {
            return Err(unknown());
        }
        let named = envelope.pointer("/source/surface").and_then(Value::as_str);
        let surface = [Surface::Service, Surface::Dataverse]
            .into_iter()
            .find(|surface| Some(surface.name().as_str()) == named)
            .ok_or_else(unknown)?;
        Ok(Self { envelope, surface })
    }

    pub fn content(&self) -> &Value {
        &self.envelope["content"]
    }

    /// A text of the whole file, by its JSON pointer.
    pub fn field(&self, at: &str) -> Option<&str> {
        self.envelope.pointer(at).and_then(Value::as_str)
    }

    pub fn states(&self, at: &str) -> bool {
        // An empty link is none.
        let value = self.envelope.pointer(at);
        value.is_some_and(|value| !value.is_null() && value != "")
    }

    /// Compares it with the flow as it is now. Refuses another tenant, place
    /// or flow.
    pub fn compare(&self, now: &Definition) -> Result<Comparison> {
        let other = |what: &str| {
            Err(PaflowError::message(format!(
                "the saved definition is of another {what} than the one this command names"
            )))
        };
        let now = &now.envelope("")?;
        let same = |key: &str| self.envelope.get(key) == now.get(key);
        if !same("tenant") {
            return other("tenant");
        }
        // The flow service does not name the organisation, and some of what is read
        // there has it beside the environment, which is enough to tell two apart.
        let named = |one: &Value| one.get("organisation").is_some();
        let unsaid = self.surface == Surface::Service && !(named(&self.envelope) && named(now));
        if !same("environment") || !(same("organisation") || unsaid) {
            return other("environment or organisation");
        }
        // The one of the flow service can change, so it counts only where no
        // row is stated.
        let id = |envelope: &Value| {
            let of = |kind: &'static str| {
                let id = envelope["ids"][kind].as_str()?;
                Some((kind, id.to_ascii_lowercase()))
            };
            of("workflow").or_else(|| of("service"))
        };
        if id(&self.envelope).is_none() || id(&self.envelope) != id(now) {
            return other("flow");
        }
        let mut found = Comparison {
            state: change(&self.envelope["state"], &now["state"]),
            name: change(&self.envelope["name"], &now["name"]),
            content: Vec::new(),
        };
        differences(
            &self.envelope["content"],
            &now["content"],
            "$",
            &mut found.content,
        );
        // The flow service has the state and the name among the rest too. They
        // are told once, and a change that only the content shows stays.
        if self.surface == Surface::Service {
            let (state, name) = (found.state.is_some(), found.name.is_some());
            found.content.retain(|one| match one.path.as_str() {
                "$.state" => !state,
                "$.displayName" => !name,
                _ => true,
            });
        }
        Ok(found)
    }
}

/// The value that was saved and the one that is there now.
pub type Change = Option<(Value, Value)>;

pub struct Comparison {
    pub state: Change,
    pub name: Change,
    pub content: Vec<Difference>,
}

fn change(saved: &Value, now: &Value) -> Change {
    (saved != now).then(|| (saved.clone(), now.clone()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub path: String,
    pub saved: Option<Value>,
    pub now: Option<Value>,
}

impl Difference {
    pub fn kind(&self) -> &'static str {
        match (&self.saved, &self.now) {
            (None, _) => "added",
            (_, None) => "removed",
            _ => "changed",
        }
    }
}

fn differences(saved: &Value, now: &Value, path: &str, found: &mut Vec<Difference>) {
    let mut one = |path: String, saved: Option<&Value>, now: Option<&Value>| match (saved, now) {
        (Some(saved), Some(now)) => differences(saved, now, &path, found),
        _ => found.push(Difference {
            path,
            saved: saved.cloned(),
            now: now.cloned(),
        }),
    };
    match (saved, now) {
        (Value::Object(saved), Value::Object(now)) => {
            for name in saved.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
                one(below(path, name), saved.get(name), now.get(name));
            }
        }
        (Value::Array(saved), Value::Array(now)) => {
            for at in 0..saved.len().max(now.len()) {
                one(format!("{path}[{at}]"), saved.get(at), now.get(at));
            }
        }
        _ if saved == now => {}
        _ => found.push(Difference {
            path: path.to_owned(),
            saved: Some(saved.clone()),
            now: Some(now.clone()),
        }),
    }
}

/// The JSON path (RFC 9535) of a key below `path`.
fn below(path: &str, name: &str) -> String {
    let plain = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    match plain {
        true => format!("{path}.{name}"),
        false => {
            format!("{path}['{}']", in_a_path(name))
        }
    }
}

/// As in a JSON string, but for the quotes.
pub fn in_a_path(name: &str) -> String {
    let text = Value::from(name).to_string();
    let inside = text[1..text.len() - 1].replace("\\\"", "\"");
    inside.replace('\'', "\\'")
}

/// Where a value looks like a secret, and like which kind. A best effort: what
/// it does not find can still be there (R-28). What it finds is not printed from
/// then on, wherever else it stands.
pub fn secrets(content: &Value, redactor: &Redactor) -> Vec<(String, &'static str)> {
    /// Anything shorter would take ordinary words out of the output.
    const SHORTEST: usize = 6;
    const SHORTEST_LINE: usize = 16;
    let mut found = Vec::new();
    look(content, "$", "", redactor, &mut found);
    for (_, _, text) in &found {
        // A key that is one stands in a path in another form.
        let escaped = in_a_path(text);
        if escaped != *text && text.len() >= SHORTEST {
            redactor.register(&escaped);
        }
        // The redactor takes each line of a text for a secret of its own, and
        // a line can be an ordinary word.
        let shortest = match text.contains(['\r', '\n']) {
            true => SHORTEST_LINE,
            false => SHORTEST,
        };
        for line in text.lines().filter(|line| line.len() >= shortest) {
            redactor.register(line);
        }
    }
    let told = found.into_iter().map(|(path, kind, _)| (path, kind));
    told.collect()
}

fn look<'a>(
    value: &'a Value,
    path: &str,
    name: &str,
    redactor: &Redactor,
    found: &mut Vec<(String, &'static str, &'a str)>,
) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let path = below(path, name);
                if let Some(kind) = secret_in("", name, redactor) {
                    found.push((path.clone(), kind, name));
                }
                look(value, &path, name, redactor, found);
            }
        }
        Value::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                look(item, &format!("{path}[{at}]"), name, redactor, found);
            }
        }
        Value::String(text) => {
            if let Some(kind) = secret_in(name, text, redactor) {
                found.push((path.to_owned(), kind, text));
            }
        }
        _ => {}
    }
}

/// What `text`, the value of `name`, looks like.
pub fn secret_in(name: &str, text: &str, redactor: &Redactor) -> Option<&'static str> {
    const HEADERS: &[&str] = &[
        "authorization",
        "x-api-key",
        "api-key",
        "x-functions-key",
        "ocp-apim-subscription-key",
    ];
    // Of the `authentication` of an HTTP action.
    const FIELDS: &[&str] = &["password", "secret", "client_secret", "clientsecret", "pfx"];
    let name = name.to_ascii_lowercase();
    let lower = text.to_ascii_lowercase();
    if redactor.recognises(text) {
        return Some("a token or a signed address");
    }
    if ["accountkey=", "sharedaccesssignature"]
        .iter()
        .any(|key| literal_after(&lower, key))
    {
        return Some("a key in a connection string");
    }
    let starts = |at: usize| at == 0 || matches!(lower.as_bytes()[at - 1], b'?' | b'&' | b';');
    for key in ["sig=", "code=", "client_secret="] {
        let mut places = lower.match_indices(key);
        if places.any(|(at, _)| starts(at) && literal_after(&lower[at..], key)) {
            return Some("a secret in an address or a form");
        }
    }
    if is_literal(text) {
        if HEADERS.contains(&name.as_str()) {
            return Some("the literal value of a header that authenticates");
        }
        if FIELDS.contains(&name.as_str()) {
            return Some("a literal password or secret");
        }
        let basic = lower.strip_prefix("basic ").map(str::trim);
        if basic.is_some_and(|rest| rest.len() >= 8 && !rest.contains(' ')) {
            return Some("Basic credentials");
        }
    }
    None
}

/// Whether something a maker typed follows `key`, and not an expression.
fn literal_after(text: &str, key: &str) -> bool {
    text.split(key).skip(1).any(|rest| {
        let value = rest.trim_start_matches(['=', ' ']);
        !value.is_empty() && !value.starts_with(['@', '&', ';'])
    })
}

/// Text without an expression, which would only point to the value. `@@` stands
/// for the character itself (Docs).
fn is_literal(text: &str) -> bool {
    let text = text.replace("@@", "");
    !text.trim().is_empty() && !text.starts_with('@') && !text.contains("@{")
}

/// Parses JSON whose meaning is not in doubt: no key twice in one object, and
/// no number that would come out as another one.
pub fn strict(text: &[u8]) -> Result<Value> {
    let failed = |error: serde_json::Error| {
        // Its own words can hold a key, which a maker chose.
        PaflowError::message(match error.to_string().starts_with(TWICE) {
            true => {
                "the definition has the same key twice in one object, so its meaning is not \
                     certain; --raw keeps the bytes as they are"
            }
            false => "the definition is not JSON that this tool can read",
        })
    };
    let mut reader = serde_json::Deserializer::from_slice(text);
    let value = Strict.deserialize(&mut reader).map_err(failed)?;
    reader.end().map_err(failed)?;
    match numbers(text).all(survives) {
        true => Ok(value),
        false => Err(PaflowError::message(
            "the definition has a number with more digits than this tool can keep; --raw keeps the \
             bytes as they are",
        )),
    }
}

const TWICE: &str = "a key twice";

struct Strict;

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, reader: D) -> std::result::Result<Value, D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON")
    }

    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> std::result::Result<Value, E> {
        let number = Number::from_f64(value).ok_or_else(|| E::custom("a number out of range"))?;
        Ok(Value::Number(number))
    }

    fn visit_str<E>(self, value: &str) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> std::result::Result<Value, A::Error> {
        let mut all = Vec::new();
        while let Some(item) = items.next_element_seed(Strict)? {
            all.push(item);
        }
        Ok(Value::Array(all))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> std::result::Result<Value, A::Error> {
        let mut all = Map::new();
        while let Some(name) = fields.next_key::<String>()? {
            let value = fields.next_value_seed(Strict)?;
            if all.insert(name, value).is_some() {
                return Err(A::Error::custom(TWICE));
            }
        }
        Ok(Value::Object(all))
    }
}

/// The text of each number in valid JSON.
fn numbers(text: &[u8]) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < text.len() {
            match text[at] {
                b'"' => {
                    at += 1;
                    while at < text.len() && text[at] != b'"' {
                        at += if text[at] == b'\\' { 2 } else { 1 };
                    }
                    at += 1;
                }
                b'-' | b'0'..=b'9' => {
                    let start = at;
                    let part = |byte: &u8| byte.is_ascii_digit() || b"+-.eE".contains(byte);
                    at += text[at..].iter().take_while(|byte| part(byte)).count();
                    return std::str::from_utf8(&text[start..at]).ok();
                }
                _ => at += 1,
            }
        }
        None
    })
}

/// Whether a number is still the same one after it was read and written.
fn survives(text: &str) -> bool {
    let written = serde_json::from_str::<Number>(text).map(|number| number.to_string());
    written.is_ok_and(|written| written == text || magnitude(&written) == magnitude(text))
}

/// The digits of a number without zeros at the ends, and its exponent.
fn magnitude(text: &str) -> Option<(bool, String, i64)> {
    let negative = text.starts_with('-');
    let text = text.trim_start_matches('-').to_ascii_lowercase();
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    let kept = digits.trim_end_matches('0');
    if kept.is_empty() {
        return Some((negative, String::new(), 0));
    }
    let exponent: i64 = exponent.trim_start_matches('+').parse().ok()?;
    let moved = digits.len() as i64 - kept.len() as i64 - fraction.len() as i64;
    Some((negative, kept.to_owned(), exponent.checked_add(moved)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_whose_meaning_is_in_doubt_is_refused() {
        for text in [
            r#"{"a": 1, "a": 1}"#,
            r#"[{"b": {"a": 1, "\u0061": 2}}]"#,
            "[12345678901234567890123]",
            "[0.12345678901234567890123]",
            "[1e999]",
            "{} {}",
        ] {
            assert!(strict(text.as_bytes()).is_err(), "{text}");
        }
        for text in [
            r#"{"a": {"a": 1}, "b": [1, 1]}"#,
            r#"["12345678901234567890123", "\"98765432109876543210987"]"#,
            "[0, -0, 1.0, 1.10, 1e3, 1E+3, 0.1, -2.50, 18446744073709551615, 1e-7]",
        ] {
            let same: Value = serde_json::from_str(text).unwrap();
            assert_eq!(strict(text.as_bytes()).unwrap(), same, "{text}");
        }
    }

    #[test]
    fn a_secret_of_several_lines_is_hidden_line_by_line() {
        let redactor = Redactor::default();
        let content = json!({"password": "canary-first-line-0001\nshort\ncanary-last-line-0002"});
        assert_eq!(secrets(&content, &redactor).len(), 1);
        for line in ["canary-first-line-0001", "canary-last-line-0002"] {
            assert!(!redactor.redact_encoded(line).contains("canary"), "{line}");
        }
        assert_eq!(redactor.redact_encoded("a short name"), "a short name");
    }

    #[test]
    fn r28_what_looks_like_a_secret_is_found_and_an_expression_is_not() {
        let redactor = Redactor::new();
        for (name, text) in [
            ("uri", "https://contoso.example/run?api=1&sig=abcdef"),
            ("uri", "https://contoso.example/api/run?code=abcdef=="),
            ("body", "client_secret=abcdef&grant_type=x"),
            ("x", "DefaultEndpointsProtocol=https;AccountKey=abcdef=="),
            ("x", "SharedAccessSignature=abcdef"),
            ("Authorization", "abcdef"),
            ("X-Api-Key", "abcdef"),
            ("ocp-apim-subscription-key", "abcdef"),
            ("custom", "Basic YWJjOmRlZg=="),
            ("password", "abcdef"),
        ] {
            assert!(secret_in(name, text, &redactor).is_some(), "{name}: {text}");
        }
        for (name, text) in [
            ("Authorization", "@parameters('key')"),
            ("Authorization", "Bearer @{outputs('token')}"),
            ("password", ""),
            ("uri", "https://contoso.example/?code=@{variables('c')}"),
            ("uri", "https://contoso.example/?postcode=1234"),
            ("text", "Basic training for everyone"),
        ] {
            assert_eq!(secret_in(name, text, &redactor), None, "{name}: {text}");
        }
    }

    #[test]
    fn differences_are_told_by_path() {
        let saved = json!({"a": 1, "b c": [1, {"d": 2}], "it's": 1, "gone": {"x": 1}});
        let now = json!({"a": 1, "b c": [1, {"d": 3}, 4], "it's": "1"});
        let mut found = Vec::new();
        differences(&saved, &now, "$", &mut found);
        let told: Vec<(&str, &str)> = found
            .iter()
            .map(|one| (one.path.as_str(), one.kind()))
            .collect();
        let expected = [
            ("$['b c'][1].d", "changed"),
            ("$['b c'][2]", "added"),
            ("$.gone", "removed"),
            ("$['it\\'s']", "changed"),
        ];
        assert_eq!(told, expected);
    }
}
