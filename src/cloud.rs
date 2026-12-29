//! The hosts a request may go to: the only source of origins
//! (`docs/SPEC.md` sections 4.5 and 5.3).
//!
//! Two hosts are the same for everybody. A Dataverse organisation has a host
//! of its own, which is read from a service's answer or typed by a person,
//! and is checked here before anything is sent to it. No host is ever built
//! from an identifier (R-07).
//!
//! Only the public cloud has a row. The research has values for the others,
//! which nobody has checked.

use std::fmt;

use url::Url;

use crate::credential::Access;
use crate::error::{PaflowError, Result};
use crate::origin::Origin;
use crate::output::sanitize;
use crate::redact::{Redactor, REDACTED};
use crate::token::Resource;

/// What an organisation's address looks like, for help and messages.
pub const EXAMPLE_ORGANISATION: &str = "https://contoso.crm.dynamics.com";

/// One cloud: where people sign in, and where each service answers.
#[derive(Debug, PartialEq, Eq)]
pub struct Cloud {
    pub name: &'static str,
    /// The sign-in service. The tenant follows as the first path segment.
    pub authority: &'static str,
    pub flow_service: &'static str,
    /// It ends in a slash: Microsoft says that it must match exactly.
    pub flow_service_audience: &'static str,
    /// What a permission's name is put behind. Clients differ on whether the
    /// audience's own slash counts (Q2).
    pub flow_service_scope: &'static str,
    pub power_platform_api: &'static str,
    pub power_platform_api_audience: &'static str,
    /// Where Dataverse organisations live, one per region (Docs, "New
    /// datacenter regions"). `crm9` is the government's and is left out.
    dataverse_suffixes: &'static [&'static str],
    /// Below this, each environment has a host that serves what went into an
    /// action and what came out (Q11, Observed 2026-12-29).
    content_suffix: &'static str,
    /// The portals whose addresses name a flow.
    portals: &'static [&'static str],
}

pub const PUBLIC: Cloud = Cloud {
    name: "public",
    authority: "https://login.microsoftonline.com",
    flow_service: "https://api.flow.microsoft.com",
    flow_service_audience: "https://service.flow.microsoft.com/",
    flow_service_scope: "https://service.flow.microsoft.com/",
    power_platform_api: "https://api.powerplatform.com",
    power_platform_api_audience: "https://api.powerplatform.com/",
    dataverse_suffixes: &[
        "crm.dynamics.com",
        "crm2.dynamics.com",
        "crm3.dynamics.com",
        "crm4.dynamics.com",
        "crm5.dynamics.com",
        "crm6.dynamics.com",
        "crm7.dynamics.com",
        "crm8.dynamics.com",
        "crm11.dynamics.com",
        "crm12.dynamics.com",
        "crm14.dynamics.com",
        "crm15.dynamics.com",
        "crm16.dynamics.com",
        "crm17.dynamics.com",
        "crm19.dynamics.com",
        "crm20.dynamics.com",
        "crm21.dynamics.com",
        "crm22.dynamics.com",
    ],
    content_suffix: ".environment.api.powerplatformusercontent.com",
    portals: &["make.powerautomate.com", "flow.microsoft.com"],
};

impl Cloud {
    /// The named delegated permissions of one service, as a sign-in asks for
    /// them. Never `.default`, and never two services at once (section 5.2).
    /// Dataverse has no narrower permission, whatever the level.
    pub fn scopes(&self, resource: &Resource, access: Access) -> String {
        let behind = |start: &str, names: &[&str]| {
            let whole: Vec<String> = names.iter().map(|name| format!("{start}{name}")).collect();
            whole.join(" ")
        };
        match resource {
            Resource::FlowService => behind(
                self.flow_service_scope,
                match access {
                    Access::Read => &["Flows.Read.All", "Activity.Read.All"],
                    Access::Write => &["Flows.Read.All", "Activity.Read.All", "Flows.Manage.All"],
                    // An administrative route refuses the others (Observed
                    // 2026-12-29: `UserImpersonationScopeMissing`).
                    Access::AdminRead => &["Flows.Read.All", "Activity.Read.All", "User"],
                    Access::AdminWrite => &[
                        "Flows.Read.All",
                        "Activity.Read.All",
                        "Flows.Manage.All",
                        "User",
                    ],
                },
            ),
            Resource::PowerPlatformApi => behind(
                self.power_platform_api_audience,
                &[
                    "EnvironmentManagement.Environments.Read",
                    "PowerAutomate.Flows.Read",
                    "Connectivity.Connections.Read",
                    "Connectivity.Connectors.Read",
                ],
            ),
            Resource::Dataverse(host) => format!("https://{host}/user_impersonation"),
        }
    }

    /// The only form of a scope that an application may ask for: everything
    /// that it was given on one service.
    pub fn application_scope(&self, host: &OrgHost) -> String {
        format!("https://{host}/.default")
    }

    /// Whether `url` is on a host that serves the contents of runs.
    pub(crate) fn serves_content(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or_default();
        let labels = host
            .strip_suffix(self.content_suffix)
            .and_then(|name| name.split_once('.'));
        let known = labels.is_some_and(|(start, end)| {
            let id = format!("{start}{end}");
            let digits = id.strip_prefix("default").unwrap_or(&id);
            end.len() == 2 && digits.len() == 32 && digits.bytes().all(|b| b.is_ascii_hexdigit())
        });
        known && is_https(url) && url.fragment().is_none()
    }

    /// Whether that host is the one of `environment`.
    fn serves_content_of(&self, environment: &str, url: &Url) -> bool {
        let host = url.host_str().unwrap_or_default();
        let name = host.strip_suffix(self.content_suffix).unwrap_or_default();
        let id = environment.replace('-', "");
        self.serves_content(url) && name.replace('.', "").eq_ignore_ascii_case(&id)
    }

    /// Whether `url` is an address in one of this cloud's portals.
    pub fn is_portal(&self, url: &Url) -> bool {
        is_https(url)
            && url
                .host_str()
                .is_some_and(|host| self.portals.contains(&host))
    }
}

/// The signed address of one content (R-10). Whoever has it can read the
/// content, so it is a secret as a whole: this type prints nothing of it, and
/// there is none that the redactor does not know.
#[derive(Clone)]
pub struct ContentLink(Url);

impl fmt::Debug for ContentLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

impl ContentLink {
    /// Only an address on the host that the environment's contents were seen on:
    /// its id without its dashes, and a dot before its last two
    /// characters. The default environment has `default` in front.
    pub fn parse(
        cloud: &Cloud,
        environment: &str,
        text: &str,
        redactor: &Redactor,
    ) -> Result<Self> {
        redactor.register(text);
        let Ok(url) = Url::parse(text) else {
            return Err(PaflowError::message(
                "the service gave an address of this content that cannot be read",
            ));
        };
        redactor.register(url.as_str());
        redactor.register_signatures(text);
        if !cloud.serves_content_of(environment, &url) {
            let host = sanitize(url.host_str().unwrap_or("[no host]"));
            return Err(PaflowError::message(format!(
                "the service says that this content is at {host}, which is not where this \
                 version knows the contents of this environment to be, or not in the form it knows. \
                 Nothing was sent there"
            )));
        }
        Ok(Self(url))
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
}

/// `https` on port 443, and no user name or password in the address.
fn is_https(url: &Url) -> bool {
    url.scheme() == "https" && url.port_or_known_default() == Some(443) && Origin::of(url).is_some()
}

/// The host of one Dataverse organisation, `contoso.crm4.dynamics.com`,
/// known to be one of this cloud's. That says it is Microsoft's. It does not
/// say whose organisation it is, or which environment it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrgHost(String);

impl OrgHost {
    /// From a host, or from an address with nothing after the host. The
    /// form with `api`, `contoso.api.crm4.dynamics.com`, is another host with
    /// a token of its own, and is kept as it is.
    pub fn parse(cloud: &Cloud, text: &str) -> Result<Self> {
        let refuse = || {
            Err(PaflowError::message(
                "that is not the address of a Dataverse organisation in the public cloud. It \
                 looks like contoso.crm4.dynamics.com, with nothing after it",
            ))
        };
        let text = text.trim();
        let address = if text.contains("://") {
            text.to_owned()
        } else {
            format!("https://{text}")
        };
        let Ok(url) = Url::parse(&address) else {
            return refuse();
        };
        if !is_https(&url) || url.path() != "/" || url.query().is_some() || url.fragment().is_some()
        {
            return refuse();
        }
        let host = url.host_str().unwrap_or_default();
        let organisation = cloud.dataverse_suffixes.iter().find_map(|suffix| {
            // The dot is part of the comparison: a name that only ends in the
            // same letters is not below `crm.dynamics.com`.
            host.strip_suffix(suffix)?.strip_suffix('.')
        });
        let name = organisation.map(|name| name.strip_suffix(".api").unwrap_or(name));
        let plain = name.is_some_and(|name| {
            !name.is_empty()
                && !name.starts_with('-')
                && !name.ends_with('-')
                && !matches!(name, "api" | "globaldisco")
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
        if !plain {
            return refuse();
        }
        Ok(Self(host.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for OrgHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fixed_host_is_https_on_443_with_nothing_after_it() {
        for text in [
            PUBLIC.authority,
            PUBLIC.flow_service,
            PUBLIC.power_platform_api,
        ] {
            let url = Url::parse(text).unwrap();
            assert!(is_https(&url) && url.path() == "/", "{text}");
        }
        assert!(PUBLIC.flow_service_audience.ends_with('/'));
        assert!(PUBLIC.power_platform_api_audience.ends_with('/'));
    }

    #[test]
    fn an_organisation_is_read_from_a_host_or_a_bare_address() {
        for (text, host) in [
            ("contoso.crm.dynamics.com", "contoso.crm.dynamics.com"),
            (
                " https://Contoso.CRM4.dynamics.com/ ",
                "contoso.crm4.dynamics.com",
            ),
            (
                "https://contoso.api.crm.dynamics.com:443",
                "contoso.api.crm.dynamics.com",
            ),
        ] {
            assert_eq!(OrgHost::parse(&PUBLIC, text).unwrap().as_str(), host);
        }
    }

    #[test]
    fn a_portal_is_an_exact_host() {
        let portal = |text: &str| PUBLIC.is_portal(&Url::parse(text).unwrap());
        assert!(portal("https://make.powerautomate.com/environments/x"));
        assert!(!portal("http://make.powerautomate.com/environments/x"));
        assert!(!portal("https://make.powerautomate.com.evil.example/"));
        assert!(!portal("https://api.flow.microsoft.com/"));
    }

    #[test]
    fn a_content_is_on_the_host_of_its_own_environment() {
        let id = "00000000-0000-4000-8000-0000000000AB";
        let start = "000000000000400080000000000000.ab";
        let default = format!("Default-{id}");
        let link = |host: &str| {
            let text = format!("https://{host}{}/x?y", PUBLIC.content_suffix);
            Url::parse(&text).unwrap()
        };
        let known =
            |environment: &str, host: &str| PUBLIC.serves_content_of(environment, &link(host));
        assert!(known(id, start) && known(&default, &format!("default{start}")));
        assert!(!known(&default, start) && !known(id, &format!("default{start}")));
        assert!(!known("00000000-0000-4000-8000-0000000000ac", start));
        assert!(!known("", "") && !known(id, ""));
    }
}
