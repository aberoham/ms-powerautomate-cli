//! Where the next page of a list is (`docs/SPEC.md` section 4.8). One loop, in
//! `http.rs`, reads every list, and asks here after each page.
//!
//! A link is followed only to the same origin and the same path as the first
//! request, as it was received. Anything else ends the list, and says so
//! (R-08).

use std::collections::HashSet;

use serde_json::Value;
use url::Url;

use crate::origin::Origin;
use crate::routes::Paging;

/// Pages read for one list.
pub const MAX_PAGES: u64 = 1000;

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// The list is whole.
    End,
    Page(Url),
    /// There is more, and it cannot be had.
    Stop(String),
}

/// One list being read.
#[derive(Debug)]
pub struct Pager {
    paging: Paging,
    origin: Option<Origin>,
    path: String,
    seen: HashSet<String>,
    last_rows: Vec<Value>,
    pages: u64,
    maximum: u64,
}

impl Pager {
    pub fn new(paging: Paging, first: &Url) -> Self {
        Self::bounded(paging, first, MAX_PAGES)
    }

    fn bounded(paging: Paging, first: &Url, maximum: u64) -> Self {
        Self {
            paging,
            origin: Origin::of(first),
            path: first.path().to_owned(),
            seen: HashSet::from([first.as_str().to_owned()]),
            last_rows: Vec::new(),
            pages: 0,
            maximum,
        }
    }

    /// The pages read so far.
    pub fn pages(&self) -> u64 {
        self.pages
    }

    /// Whether `body` says that another page follows, whoever asks for it.
    pub fn has_more(&self, body: &Value) -> bool {
        self.link(body).is_some() || continuation_token(body)
    }

    fn link<'a>(&self, body: &'a Value) -> Option<&'a Value> {
        let names: &[&str] = match self.paging {
            Paging::Single => &[],
            // The Power Platform API writes it both ways (Docs).
            Paging::NextLink => NEXT_LINKS,
            Paging::Dataverse => &["@odata.nextLink"],
        };
        links(body, names).next()
    }

    /// What follows the page `body`, whose rows were `rows`.
    pub fn after(&mut self, body: &Value, rows: &[Value]) -> Next {
        self.pages += 1;
        let same = !rows.is_empty() && self.last_rows == rows;
        self.last_rows = rows.to_vec();
        let stop = |why: &str| Next::Stop(why.to_owned());
        let Some(link) = self.link(body) else {
            if continuation_token(body) {
                return stop("the service gave a token for the next page and no address for it");
            }
            return Next::End;
        };
        if matches!(self.paging, Paging::NextLink)
            && links(body, NEXT_LINKS).any(|other| other != link)
        {
            return stop("the service gave two different links to the next page");
        }
        let Some(next) = link.as_str().and_then(|text| Url::parse(text).ok()) else {
            return stop("the link to the next page cannot be read");
        };
        let origin = Origin::of(&next);
        if origin.is_none() || origin != self.origin {
            // The host alone: the rest of a link can hold a token.
            return Next::Stop(format!(
                "the link to the next page leads to another host, {}",
                next.host_str().unwrap_or("which has no name")
            ));
        }
        if next.path() != self.path {
            return stop("the link to the next page leads to another list");
        }
        if !self.seen.insert(next.as_str().to_owned()) {
            return stop("the service repeated a link to a page");
        }
        if same {
            return stop("the service sent the same page again");
        }
        if self.pages >= self.maximum {
            return Next::Stop(format!(
                "the list did not end within {} pages",
                self.maximum
            ));
        }
        Next::Page(next)
    }
}

const NEXT_LINKS: &[&str] = &["nextLink", "@odata.nextLink"];

/// The links to a next page that `body` has under `names`.
fn links<'a>(body: &'a Value, names: &'a [&'a str]) -> impl Iterator<Item = &'a Value> {
    names
        .iter()
        .filter_map(|name| body.get(name))
        .filter(|link| !link.is_null() && link.as_str() != Some(""))
}

/// Whether an answer holds a token for the next page. No route is known to
/// need it, so it is noticed and not used.
fn continuation_token(body: &Value) -> bool {
    ["continuationToken", "continuationtoken"]
        .iter()
        .filter_map(|name| body.get(name))
        .any(|token| !token.is_null() && token.as_str() != Some(""))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FIRST: &str = "https://api.flow.microsoft.com/flows?api-version=1";

    fn pager() -> Pager {
        Pager::bounded(Paging::NextLink, &Url::parse(FIRST).unwrap(), 3)
    }

    #[test]
    fn a_page_without_a_link_is_the_last() {
        for body in [
            json!({"value": []}),
            json!({"nextLink": null}),
            json!({"nextLink": ""}),
        ] {
            assert_eq!(pager().after(&body, &[]), Next::End, "{body}");
        }
    }

    #[test]
    fn two_links_that_differ_are_not_followed() {
        let page = |page: u32| format!("{FIRST}&page={page}");
        let body = json!({"nextLink": page(2), "@odata.nextLink": page(3)});
        assert!(matches!(pager().after(&body, &[]), Next::Stop(why) if why.contains("two")));
        let body = json!({"nextLink": page(2), "@odata.nextLink": page(2)});
        assert!(matches!(pager().after(&body, &[]), Next::Page(_)));
    }

    #[test]
    fn a_link_that_never_ends_stops_at_the_ceiling() {
        let mut pager = pager();
        for page in 1..3 {
            let body = json!({"nextLink": format!("{FIRST}&page={page}")});
            assert!(matches!(pager.after(&body, &[]), Next::Page(_)));
        }
        let body = json!({"nextLink": format!("{FIRST}&page=3")});
        assert!(matches!(pager.after(&body, &[]), Next::Stop(why) if why.contains("3 pages")));
    }

    #[test]
    fn the_same_page_under_another_address_is_no_progress() {
        let mut pager = pager();
        let body = |page: u32| json!({"nextLink": format!("{FIRST}&page={page}")});
        let rows = [json!({"id": "a"})];
        assert!(matches!(pager.after(&body(1), &rows), Next::Page(_)));
        assert!(matches!(pager.after(&body(2), &rows), Next::Stop(why) if why.contains("same")));
    }

    #[test]
    fn a_token_without_a_link_is_not_the_end() {
        let body = json!({"value": [], "continuationToken": "x"});
        assert!(pager().has_more(&body));
        assert!(matches!(pager().after(&body, &[]), Next::Stop(_)));
    }

    #[test]
    fn a_link_is_looked_for_only_under_the_name_the_surface_uses() {
        let first = Url::parse("https://contoso.crm.dynamics.com/api/data/v9.2/workflows").unwrap();
        let mut pager = Pager::new(Paging::Dataverse, &first);
        let body = json!({"@odata.nextLink": format!("{first}?$skiptoken=x")});
        assert!(matches!(pager.after(&body, &[]), Next::Page(_)));
        let mut pager = Pager::new(Paging::Dataverse, &first);
        let body = json!({"nextLink": format!("{first}?$skiptoken=x")});
        assert!(matches!(pager.after(&body, &[]), Next::End));
    }
}
