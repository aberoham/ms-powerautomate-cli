//! Identifiers, and what a person may type to name something
//! (`docs/SPEC.md` sections 3.4 and 4.7).
//!
//! A flow has four identifiers on two services. Each has its own type here,
//! so a function that needs one cannot be given another (R-18).

use std::fmt;

use url::Url;

use crate::cloud::{Cloud, OrgHost};
use crate::error::{PaflowError, Result};

/// Percent-encodes everything except RFC 3986's unreserved characters. It
/// runs once, when a request is built, and nothing else encodes.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Text that stands for one thing on a service and has no form of its own
/// that the tool relies on. `.` and `..` are refused: an address drops them,
/// encoded or not, and the request would go somewhere else. Spaces at the ends
/// are kept, because a name can have them.
fn opaque(text: &str, what: &str) -> Result<String> {
    if text.trim().is_empty() {
        return Err(PaflowError::message(format!("{what} is empty")));
    }
    if matches!(text, "." | "..") || text.chars().any(char::is_control) {
        return Err(PaflowError::message(format!("{what} is not valid")));
    }
    Ok(text.to_owned())
}

macro_rules! opaque_id {
    ($(#[$doc:meta])* $name:ident, $what:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(text: &str) -> Result<Self> {
                opaque(text, $what).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// The id as one segment of a path.
            pub fn segment(&self) -> String {
                encode(&self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

opaque_id!(
    /// An environment. Often a GUID, but the default one is
    /// `Default-<guid>`, so nothing checks for a GUID (R-19).
    EnvironmentId,
    "the environment id"
);
opaque_id!(
    /// A run: about 33 capital letters and digits, not a GUID (R-19).
    RunId,
    "the run id"
);
opaque_id!(
    /// An action, by its name in the definition.
    ActionName,
    "the action's name"
);
opaque_id!(
    /// `000001-000000`: one time that an action in a loop ran.
    RepetitionName,
    "the repetition's name"
);
opaque_id!(
    /// A trigger, by its name in the definition.
    TriggerName,
    "the trigger's name"
);
opaque_id!(
    /// The name of a flow on the flow service, which the portal's address
    /// shows.
    FlowName,
    "the flow id"
);

/// `8-4-4-4-12` hexadecimal digits and nothing stricter: Microsoft makes ids
/// whose version and variant digits no standard allows (m365#7678). Kept in
/// lower case, so that two spellings are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct Guid(String);

impl TryFrom<String> for Guid {
    type Error = &'static str;

    fn try_from(text: String) -> std::result::Result<Self, Self::Error> {
        // The text is not quoted: it could be anything.
        Self::parse(&text).ok_or("not an id of the form 8-4-4-4-12")
    }
}

impl Guid {
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split('-').collect();
        let form = parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
            && parts
                .iter()
                .all(|part| part.bytes().all(|byte| byte.is_ascii_hexdigit()));
        form.then(|| Self(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! dataverse_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(Guid);

        impl $name {
            pub fn new(id: Guid) -> Self {
                Self(id)
            }

            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }
    };
}

dataverse_id!(
    /// `workflowid`, the key of a flow's row in Dataverse.
    WorkflowId
);
dataverse_id!(
    /// `workflowidunique`.
    WorkflowUniqueId
);
dataverse_id!(
    /// `resourceid`.
    ResourceId
);

/// How a person named an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentRef {
    /// An id or an exact display name. Which one is known only when the
    /// environments have been read.
    IdOrName(String),
    /// `org:<host>`: a Dataverse organisation, tied to no environment (R-37).
    Organisation(OrgHost),
}

impl EnvironmentRef {
    pub fn parse(cloud: &Cloud, text: &str) -> Result<Self> {
        if let Some(host) = text.trim().strip_prefix("org:") {
            return OrgHost::parse(cloud, host).map(Self::Organisation);
        }
        opaque(text, "the environment").map(Self::IdOrName)
    }
}

/// How a person named a flow. It records which kind of id was given, and no
/// id is ever tried as another kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowRef {
    /// `service:<id>`.
    Service(FlowName),
    /// An address copied from the portal, which names its environment too.
    Portal {
        environment: EnvironmentId,
        flow: FlowName,
    },
    /// `workflow:<id>`.
    Workflow(WorkflowId),
    /// `unique:<id>`.
    Unique(WorkflowUniqueId),
    /// `resource:<id>`.
    Resource(ResourceId),
    /// An id without a kind. Each service is asked for its own.
    Bare(Guid),
    /// An exact display name.
    Name(String),
}

impl FlowRef {
    pub fn parse(cloud: &Cloud, text: &str) -> Result<Self> {
        let guid = |value: &str| {
            Guid::parse(value.trim()).ok_or_else(|| {
                PaflowError::message(
                    "workflow:, unique: and resource: take an id such as \
                     00000000-0000-4000-8000-000000000001",
                )
            })
        };
        if let Some((kind, value)) = text.split_once(':') {
            match kind {
                "service" => return FlowName::parse(value).map(Self::Service),
                "workflow" => return guid(value).map(|id| Self::Workflow(WorkflowId::new(id))),
                "unique" => return guid(value).map(|id| Self::Unique(WorkflowUniqueId::new(id))),
                "resource" => return guid(value).map(|id| Self::Resource(ResourceId::new(id))),
                _ => {
                    let scheme = kind.trim_start().to_ascii_lowercase();
                    if value.starts_with("//") && matches!(scheme.as_str(), "http" | "https") {
                        return portal(cloud, text.trim());
                    }
                }
            }
        }
        if let Some(id) = Guid::parse(text.trim()) {
            return Ok(Self::Bare(id));
        }
        opaque(text, "the flow").map(Self::Name)
    }
}

/// `/environments/<env>/flows/<id>/details` on a portal's host,
/// with `manage` in front in older addresses and `shared` before the id of
/// somebody else's flow. In the address of a solution, which of the flow's
/// ids stands there is not known (m365#7695), so that one is refused.
fn portal(cloud: &Cloud, text: &str) -> Result<FlowRef> {
    let refuse = |why: &str| {
        Err(PaflowError::message(format!(
            "{why}. Give the flow as service:<id> or workflow:<id>, or by its name"
        )))
    };
    // Reading an address resolves these, so another flow would be meant than
    // the one that a person sees.
    let steps = text
        .split(['/', '\\', '?', '#'])
        .map(|part| part.to_ascii_lowercase().replace("%2e", "."))
        .any(|part| part == "." || part == "..");
    if steps || text.chars().any(char::is_control) {
        return refuse("that address cannot be read");
    }
    let Ok(url) = Url::parse(text) else {
        return refuse("that address cannot be read");
    };
    if !cloud.is_portal(&url) {
        return refuse("that address is not one of the Power Automate portal");
    }
    let mut parts: Vec<&str> = url
        .path_segments()
        .map(|parts| parts.collect())
        .unwrap_or_default();
    if parts.first() == Some(&"manage") {
        parts.remove(0);
    }
    if parts.get(3) == Some(&"shared") {
        parts.remove(3);
    }
    match parts.as_slice() {
        ["environments", _, "solutions", ..] => {
            refuse("an address inside a solution does not say which kind of id it holds")
        }
        // An id that had to be encoded in the address is not one of these.
        ["environments", environment, "flows", flow, ..]
            if !environment.contains('%') && !flow.contains('%') =>
        {
            Ok(FlowRef::Portal {
                environment: EnvironmentId::parse(environment)?,
                flow: FlowName::parse(flow)?,
            })
        }
        _ => refuse("that address does not name a flow in an environment"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::PUBLIC;

    const ID: &str = "00000000-0000-4000-8000-000000000001";

    fn flow(text: &str) -> Result<FlowRef> {
        FlowRef::parse(&PUBLIC, text)
    }

    #[test]
    fn an_empty_value_is_refused_everywhere() {
        for text in ["", "  ", "service:", "service: ", "workflow:", "unique:"] {
            assert!(flow(text).is_err(), "{text:?}");
        }
        assert!(EnvironmentRef::parse(&PUBLIC, " ").is_err());
        assert!(EnvironmentRef::parse(&PUBLIC, "org:").is_err());
        assert!(RunId::parse("").is_err());
    }

    #[test]
    fn a_name_may_hold_a_colon_or_look_like_almost_anything() {
        for text in [
            "Weekly: report",
            " Weekly ",
            "Service desk",
            "a/b?c#d",
            "https",
            "50%",
        ] {
            assert_eq!(flow(text).unwrap(), FlowRef::Name(text.into()), "{text}");
        }
    }

    #[test]
    fn a_guid_is_five_groups_of_hexadecimal_digits() {
        // Version 0 and variant 0, which a strict reader refuses.
        let odd = ["0000000F", "-0000-0000-0000-000000000001"].concat();
        let odd = odd.as_str();
        assert_eq!(Guid::parse(odd).unwrap().as_str(), odd.to_lowercase());
        for text in [
            "",
            "00000000000040008000000000000001",
            "{00000000-0000-4000-8000-000000000001}",
            "00000000-0000-4000-8000-00000000000g",
            "00000000-0000-4000-8000-0000000000011",
        ] {
            assert!(Guid::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_portal_address_gives_its_environment_and_flow() {
        let expected = FlowRef::Portal {
            environment: EnvironmentId::parse(&format!("Default-{ID}")).unwrap(),
            flow: FlowName::parse(ID).unwrap(),
        };
        for path in ["", "/details", "/runs/0858", "?v3=true"] {
            let address = format!(
                "https://make.powerautomate.com/environments/Default-{ID}/flows/{ID}{path}"
            );
            assert_eq!(flow(&address).unwrap(), expected, "{path}");
        }
        for start in ["manage/environments", "environments"] {
            let address = format!(
                "https://flow.microsoft.com/{start}/Default-{ID}/flows/shared/{ID}/details"
            );
            assert_eq!(flow(&address).unwrap(), expected, "{start}");
        }
    }

    #[test]
    fn an_address_that_does_not_name_a_flow_is_refused_and_not_taken_as_a_name() {
        for address in [
            format!("https://make.powerautomate.com/environments/{ID}/solutions/{ID}/flows/{ID}"),
            format!("https://make.powerautomate.com/environments/{ID}/flows"),
            format!("https://make.powerautomate.com/environments/{ID}/flows/a%2Fb"),
            format!("https://files.contoso.example/environments/{ID}/flows/{ID}"),
            format!("http://make.powerautomate.com/environments/{ID}/flows/{ID}"),
            format!("HTTPS://make.powerautomate.com/environments/{ID}/solutions/{ID}/flows/{ID}"),
            format!("https://make.powerautomate.com/environments/{ID}/flows/first/%2e%2E/{ID}"),
            format!("https://make.powerautomate.com/environments/{ID}/flows/first/../{ID}"),
            "https://".into(),
        ] {
            assert!(flow(&address).is_err(), "{address}");
        }
    }
}
