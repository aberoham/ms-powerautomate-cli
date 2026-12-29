//! What may reach the network, checked in the source (`docs/SPEC.md` section
//! 4.3).

use std::fs;
use std::path::Path;

/// Every file of `src`, with its code up to its tests.
fn sources() -> Vec<(String, String)> {
    fn walk(folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let code: Vec<&str> = code
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            // The path below `src`: `auth.rs` is not `commands/auth.rs`.
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
            let below = path.strip_prefix(root).unwrap();
            let name = below.to_str().unwrap().replace('\\', "/");
            found.push((name, code.join("\n")));
        }
    }
    let mut found = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.len() > 10);
    found
}

#[test]
fn r29_only_the_transport_sends_and_changes_have_one_way_in() {
    for (name, code) in sources() {
        if name == "auth.rs" {
            // The identity protocol: one place, and POST alone (R-40).
            assert_eq!(code.matches(".post(address)").count(), 1);
            assert_eq!(code.matches(".send()").count(), 1);
            assert!(!code.contains("reqwest::"));
            continue;
        }
        if name != "http.rs" {
            assert!(!code.contains("reqwest"), "{name} uses the HTTP client");
            continue;
        }
        // One place chooses a method, by the write route it was given.
        assert_eq!(code.matches(".post(").count(), 1);
        assert_eq!(code.matches(".patch(").count(), 1);
        assert_eq!(code.matches(".delete(").count(), 1);
        for method in [".put(", ".request(", ".execute(", "Method::PUT"] {
            assert!(!code.contains(method), "{name} has {method}");
        }
        assert_eq!(code.matches(".send()").count(), 1);
        assert_eq!(code.matches(".bearer_auth(").count(), 1);
    }
    // Only `safety.rs` makes an approved write, and it sends it in one place.
    for (name, code) in sources() {
        let made = code.matches("ApprovedWrite(").count();
        let sent = code.matches("transport.send(").count();
        match name.as_str() {
            "safety.rs" => assert_eq!((made, sent), (2, 1), "the type, and one use"),
            _ => assert_eq!((made, sent), (0, 0), "{name}"),
        }
    }
}

#[test]
fn r29_reads_and_changes_are_lists_of_their_own() {
    use ms_powerautomate_cli::routes::{ALL, ALL_WRITES};
    let reads: Vec<&str> = ALL.iter().map(|route| route.name).collect();
    for route in ALL_WRITES {
        assert!(!reads.contains(&route.at.name), "{}", route.at.name);
        assert!(!route.accepts.is_empty());
    }
    let declared: usize = sources()
        .iter()
        .map(|(_, code)| code.matches(": WriteRoute = WriteRoute {").count())
        .sum();
    assert_eq!(
        declared,
        ALL_WRITES.len(),
        "a write route is not in the list"
    );
}

#[test]
fn r05_hosts_and_versions_are_written_in_one_place() {
    for (name, code) in sources() {
        if !matches!(name.as_str(), "cloud.rs") {
            for host in [
                "microsoft.com",
                "microsoftonline.com",
                "powerplatform.com",
                "powerplatformusercontent.com",
                "powerautomate.com",
                "dynamics.com",
            ] {
                assert!(!code.contains(host), "{name} names a host of {host}");
            }
        }
        if name != "routes.rs" {
            assert!(!code.contains("api-version"), "{name} sets a version");
            assert!(
                !code.contains("/scopes/admin/"),
                "{name} has an admin address"
            );
        }
    }
}

#[test]
fn every_route_is_listed_once_and_whole() {
    use ms_powerautomate_cli::routes::{Service, ALL};
    let mut names = std::collections::BTreeSet::new();
    for route in ALL {
        assert!(names.insert(route.name), "{} is there twice", route.name);
        assert!(route.path.starts_with('/'), "{}", route.name);
        assert!(!route.path.contains(['?', '#']), "{}", route.name);
        assert!(!route.callers.is_empty(), "{}", route.name);
        // Dataverse has its version in the path, and a signed address in itself.
        let versioned = route.api_version.is_some();
        let own = matches!(route.service, Service::Dataverse | Service::RunContent);
        assert_eq!(versioned, !own);
    }
    let declared: usize = sources()
        .iter()
        .map(|(_, code)| code.matches(": Route = Route {").count())
        .sum();
    assert_eq!(declared, ALL.len(), "a route is not in the list");
}
