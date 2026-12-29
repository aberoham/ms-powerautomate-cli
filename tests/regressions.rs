//! One test or more for each rule of `docs/SPEC.md` section 9.2 that the
//! steps built so far must keep. A rule may not be dropped without editing
//! that table.

use std::fs;
use std::path::{Path, PathBuf};

use ms_powerautomate_cli::cloud::{OrgHost, PUBLIC};
use ms_powerautomate_cli::error::PaflowError;
use ms_powerautomate_cli::files::{Existing, NewFile};
use ms_powerautomate_cli::ids::{
    EnvironmentId, EnvironmentRef, FlowName, FlowRef, Guid, ResourceId, RunId, WorkflowId,
    WorkflowUniqueId,
};
use ms_powerautomate_cli::odata::ODataLiteral;
use ms_powerautomate_cli::output::{
    Completeness, OutputFormat, OutputOptions, Reason, Source, SourceStatus,
};
use serde_json::json;
use url::Url;

const LIMIT: u64 = 1024;

fn save(path: &Path, existing: Existing, content: &[u8]) -> Result<PathBuf, PaflowError> {
    let mut file = NewFile::create(path, existing, LIMIT)?;
    file.append(content)?;
    file.place()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn is_target_exists(error: &PaflowError) -> bool {
    error.metadata().0 == "TargetExists"
}

#[test]
fn r36_results_only_cannot_hide_an_outcome_that_is_not_plainly_complete() {
    let options = OutputOptions {
        format: OutputFormat::Json,
        results_only: true,
    };
    let source = |status| Source {
        status,
        reason: None,
        pages: None,
        items: None,
        covers: None,
    };
    let with_source = |status| {
        let mut outcome = Completeness::local();
        outcome.sources.insert("dataverse".into(), source(status));
        outcome
    };
    let mut explained = with_source(SourceStatus::Read);
    explained.sources.get_mut("dataverse").unwrap().reason = Some("why".into());
    for outcome in [
        Completeness {
            complete: false,
            ..Completeness::local()
        },
        Completeness {
            limited: true,
            ..Completeness::local()
        },
        Completeness {
            lossy: true,
            ..Completeness::local()
        },
        Completeness {
            unresolved: 1,
            ..Completeness::local()
        },
        Completeness {
            reasons: vec![Reason::StoppedEarly],
            ..Completeness::local()
        },
        explained,
        with_source(SourceStatus::Failed),
        with_source(SourceStatus::StoppedEarly),
        with_source(SourceStatus::NotApplicable),
        with_source(SourceStatus::NotConsented),
        with_source(SourceStatus::SignInNeeded),
    ] {
        let document = options.document(&["a"], 1, &outcome).unwrap();
        assert_eq!(document.stdout, json!(["a"]));
        assert_eq!(
            document.scope,
            Some(json!({ "outcome": outcome })),
            "{outcome:?}"
        );
    }
}

#[test]
fn r38_a_new_file_appears_whole_and_private() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    let mut file = NewFile::create(&path, Existing::Keep, LIMIT).unwrap();
    file.append(b"first ").unwrap();
    assert!(
        !path.exists(),
        "the name appeared before the content was whole"
    );
    file.append(b"second").unwrap();
    assert_eq!(file.written(), 12);
    assert_eq!(file.place().unwrap(), path);
    assert_eq!(fs::read(&path).unwrap(), b"first second");
    assert_eq!(names(dir.path()), ["flow.json"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn r38_an_existing_file_is_kept_without_force() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    fs::write(&path, "mine").unwrap();
    let error = save(&path, Existing::Keep, b"new").unwrap_err();
    assert!(is_target_exists(&error), "{error}");
    assert!(error.to_string().contains("--force"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), b"mine");
    assert_eq!(names(dir.path()), ["flow.json"]);
}

/// The name is taken while the content is being written.
#[test]
fn r38_a_file_that_appears_during_the_write_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    let mut file = NewFile::create(&path, Existing::Keep, LIMIT).unwrap();
    file.append(b"new").unwrap();
    fs::write(&path, "mine").unwrap();
    let error = file.place().unwrap_err();
    assert!(is_target_exists(&error), "{error}");
    assert_eq!(fs::read(&path).unwrap(), b"mine");
    assert_eq!(names(dir.path()), ["flow.json"]);
}

/// Many writers race for one name, past every check made beforehand: the
/// operation that places the file must itself refuse a name that exists.
#[test]
fn r38_of_many_writers_racing_for_one_name_exactly_one_wins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    for _ in 0..20 {
        let ready = std::sync::Barrier::new(8);
        let results: Vec<_> = std::thread::scope(|scope| {
            let writers: Vec<_> = (0..8)
                .map(|writer: u8| {
                    let (path, ready) = (&path, &ready);
                    scope.spawn(move || {
                        let mut file = NewFile::create(path, Existing::Keep, LIMIT).unwrap();
                        file.append(&[writer]).unwrap();
                        ready.wait();
                        file.place().map(|_| writer)
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap())
                .collect()
        });
        let winners: Vec<u8> = results
            .iter()
            .filter_map(|result| result.as_ref().ok().copied())
            .collect();
        assert_eq!(winners.len(), 1, "{results:?}");
        assert_eq!(fs::read(&path).unwrap(), winners);
        assert_eq!(names(dir.path()), ["flow.json"]);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn r38_force_replaces_a_plain_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    fs::write(&path, "old, and longer than the new").unwrap();
    save(&path, Existing::Replace, b"new").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    assert!(save(&folder, Existing::Replace, b"new").is_err());
    assert_eq!(names(dir.path()), ["flow.json", "folder"]);
}

#[cfg(unix)]
#[test]
fn r38_a_symlink_is_never_written_through() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.json");
    fs::write(&target, "mine").unwrap();
    let missing = dir.path().join("missing.json");
    for (name, to) in [("link", &target), ("dangling", &missing)] {
        let link = dir.path().join(name);
        symlink(to, &link).unwrap();
        for existing in [Existing::Keep, Existing::Replace] {
            let error = save(&link, existing, b"new").unwrap_err();
            assert!(error.to_string().contains("is a link"), "{error}");
        }
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    }
    assert_eq!(fs::read(&target).unwrap(), b"mine");
    assert_eq!(names(dir.path()), ["dangling", "link", "target.json"]);

    // One that appears during the write.
    for existing in [Existing::Keep, Existing::Replace] {
        let late = dir.path().join("late.json");
        let mut file = NewFile::create(&late, existing, LIMIT).unwrap();
        file.append(b"new").unwrap();
        symlink(&target, &late).unwrap();
        assert!(file.place().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"mine");
        fs::remove_file(&late).unwrap();
    }
    assert_eq!(names(dir.path()), ["dangling", "link", "target.json"]);
}

/// An interrupted command drops the file it was writing.
#[tokio::test]
async fn r38_an_interrupted_write_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    let kept = dir.path().join("kept.json");
    fs::write(&kept, "mine").unwrap();
    for (path, existing) in [(&path, Existing::Keep), (&kept, Existing::Replace)] {
        let mut writing = Box::pin(async {
            let mut file = NewFile::create(path, existing, LIMIT).unwrap();
            file.append(b"part").unwrap();
            std::future::pending::<()>().await;
            file.place().unwrap();
        });
        tokio::select! {
            biased;
            () = &mut writing => unreachable!(),
            () = std::future::ready(()) => {}
        }
        assert_eq!(names(dir.path()).len(), 2, "the write had not begun");
        drop(writing);
        assert_eq!(names(dir.path()), ["kept.json"]);
    }
    assert_eq!(fs::read(&kept).unwrap(), b"mine");
}

/// A real signal, delivered to a child process while it holds a partial file.
#[cfg(unix)]
#[test]
fn r38_a_signal_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "signalled_child", "--ignored"])
        .env("PAFLOW_TEST_FOLDER", dir.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
    // The child leaves this only when the signal reached it as an interrupt.
    assert_eq!(names(dir.path()), ["interrupted"]);
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "run by r38_a_signal_leaves_nothing"]
async fn signalled_child() {
    use ms_powerautomate_cli::env::{Interrupt, Signals};
    let Some(folder) = std::env::var_os("PAFLOW_TEST_FOLDER").map(PathBuf::from) else {
        return;
    };
    // The order in `cli::drive`: the interrupt first, then the command,
    // which here is signalled before it first waits.
    tokio::select! {
        biased;
        () = Signals.wait() => {}
        () = async {
            let mut file =
                NewFile::create(&folder.join("flow.json"), Existing::Keep, LIMIT).unwrap();
            file.append(b"part").unwrap();
            let sent = std::process::Command::new("kill")
                .args(["-TERM", &std::process::id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
            std::future::pending::<()>().await;
            file.place().unwrap();
        } => {}
    }
    assert_eq!(names(&folder), [""; 0]);
    fs::write(folder.join("interrupted"), "").unwrap();
}

#[test]
fn r38_content_over_the_limit_leaves_nothing_and_cannot_be_placed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flow.json");
    let mut file = NewFile::create(&path, Existing::Keep, 4).unwrap();
    file.append(b"1234").unwrap();
    let error = file.append(b"5").unwrap_err();
    assert_eq!(error.metadata().0, "TooLarge");
    assert!(file.place().is_err());
    assert_eq!(names(dir.path()), [""; 0]);
}

/// A write that the system refuses part way, as a full disk does. The limit
/// on file size belongs to a child process, which runs the ignored test
/// below.
#[cfg(unix)]
#[test]
fn r38_a_write_the_system_refuses_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new("sh")
        // One block is 512 or 1024 bytes. The signal is ignored, so the
        // write fails with an error instead of ending the process.
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 8; exec \"$0\" --exact refused_write_child --ignored",
        ])
        .arg(std::env::current_exe().unwrap())
        .env("PAFLOW_TEST_FOLDER", dir.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    // The child leaves this only when its write was refused.
    assert_eq!(names(dir.path()), ["refused"]);
}

#[cfg(unix)]
#[test]
#[ignore = "run by r38_a_write_the_system_refuses_leaves_nothing"]
fn refused_write_child() {
    let Some(folder) = std::env::var_os("PAFLOW_TEST_FOLDER").map(PathBuf::from) else {
        return;
    };
    let path = folder.join("flow.json");
    let mut file = NewFile::create(&path, Existing::Keep, u64::MAX).unwrap();
    let error = file.append(&[0; 64 * 1024]).unwrap_err();
    assert!(error.to_string().starts_with("saving "), "{error}");
    assert!(file.place().is_err());
    assert_eq!(names(&folder), [""; 0]);
    fs::write(folder.join("refused"), "").unwrap();
}

const FLOW: &str = "00000000-0000-4000-8000-000000000001";

/// The only place that puts a host together is the cloud table. Everywhere
/// else, a host next to a value to be filled in is an identifier becoming
/// part of a host.
#[test]
fn r07_no_host_is_built_from_an_identifier() {
    fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.len() > 10);
    for path in found {
        let text = fs::read_to_string(&path).unwrap();
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for host in ["dynamics.com", "powerplatform.com", "flow.microsoft.com"] {
            for (at, _) in code.match_indices(host) {
                // What stands before the host in the same string.
                let before = code[..at].rsplit(['"', '\n']).next().unwrap();
                assert!(!before.contains('}'), "{} builds a host", path.display());
            }
        }
    }
    // An id is not a host either.
    assert!(OrgHost::parse(&PUBLIC, FLOW).is_err());
    assert!(EnvironmentRef::parse(&PUBLIC, &format!("org:{FLOW}")).is_err());
}

#[test]
fn r09_a_host_is_matched_on_a_dot_boundary_with_https_and_port_443() {
    assert!(OrgHost::parse(&PUBLIC, "https://contoso.crm4.dynamics.com/").is_ok());
    // In parts, because the public-data lint refuses these addresses whole.
    let (https, at) = ("https://", '@');
    for text in [
        // The substring match that Microsoft's client makes lets this pass.
        "https://contoso.crm.dynamics.com.evil.example/",
        "https://crm.dynamics.com/",
        "https://.crm.dynamics.com/",
        "https://contoso.dynamics.com/",
        "https://contoso.crm.dynamics.com./",
        "http://contoso.crm.dynamics.com/",
        "https://contoso.crm.dynamics.com:8443/",
        "https://contoso.crm.dynamics.com/api",
        "https://contoso.crm.dynamics.com/?x=1",
        "https://contoso.crm.dynamics.com/#x",
        "https://evil.example/contoso.crm.dynamics.com",
        "https://evil.example\\.crm.dynamics.com/",
        &format!("{https}user{at}contoso.crm.dynamics.com/"),
        &format!("{https}contoso.crm.dynamics.com{at}evil.example/"),
        &format!("{https}evil{}", "crm.dynamics.com/"),
        "ftp://contoso.crm.dynamics.com/",
        "",
    ] {
        assert!(OrgHost::parse(&PUBLIC, text).is_err(), "{text}");
    }
    // Two labels in front would be somebody else's name for the host.
    let two = ["a.", "contoso.crm.dynamics.com"].concat();
    assert!(OrgHost::parse(&PUBLIC, &two).is_err());
}

/// That one kind of id cannot be passed as another is checked by the
/// compiler. This checks that the kind a person gave is the one recorded.
#[test]
fn r18_a_flow_reference_keeps_the_kind_of_id_it_was_given() {
    let parse = |text: &str| FlowRef::parse(&PUBLIC, text).unwrap();
    let id = Guid::parse(FLOW).unwrap();
    assert_eq!(
        parse(&format!("workflow:{FLOW}")),
        FlowRef::Workflow(WorkflowId::new(id.clone()))
    );
    assert_eq!(
        parse(&format!("unique:{FLOW}")),
        FlowRef::Unique(WorkflowUniqueId::new(id.clone()))
    );
    assert_eq!(
        parse(&format!("resource:{FLOW}")),
        FlowRef::Resource(ResourceId::new(id.clone()))
    );
    assert_eq!(
        parse(&format!("service:{FLOW}")),
        FlowRef::Service(FlowName::parse(FLOW).unwrap())
    );
    assert_eq!(parse(FLOW), FlowRef::Bare(id));
    let all: Vec<FlowRef> = ["", "service:", "workflow:", "unique:", "resource:"]
        .iter()
        .map(|kind| parse(&format!("{kind}{FLOW}")))
        .collect();
    for (at, one) in all.iter().enumerate() {
        assert!(!all[at + 1..].contains(one), "{one:?}");
    }
    assert!(FlowRef::parse(&PUBLIC, "workflow:Weekly report").is_err());
}

#[test]
fn r19_an_id_that_is_not_a_guid_is_accepted_and_cannot_change_a_path() {
    let run = "08584000000000000000000000000CU00";
    assert_eq!(RunId::parse(run).unwrap().segment(), run);
    let default = format!("Default-{FLOW}");
    assert_eq!(EnvironmentId::parse(&default).unwrap().segment(), default);
    for (text, expected) in [
        ("a/b", "a%2Fb"),
        ("a?b=1", "a%3Fb%3D1"),
        ("a#b", "a%23b"),
        ("a/../../b", "a%2F..%2F..%2Fb"),
        ("a%2Fb", "a%252Fb"),
        ("%2e%2e", "%252e%252e"),
        ("\\..\\b", "%5C..%5Cb"),
    ] {
        let segment = EnvironmentId::parse(text).unwrap().segment();
        assert_eq!(segment, expected);
        assert_eq!(RunId::parse(text).unwrap().segment(), expected);
        assert_eq!(FlowName::parse(text).unwrap().segment(), expected);
        let address = format!("https://api.flow.microsoft.com/environments/{segment}/flows");
        let url = Url::parse(&address).unwrap();
        assert_eq!(url.path_segments().unwrap().count(), 3, "{text}");
        assert_eq!(url.as_str(), address, "{text}");
        assert!(url.path().ends_with("/flows"), "{text}");
    }
    for text in [".", "..", "a\nb", "", " "] {
        assert!(EnvironmentId::parse(text).is_err(), "{text:?}");
        assert!(RunId::parse(text).is_err(), "{text:?}");
    }
}

/// The half about file names comes with the first command that writes one.
#[test]
fn r20_a_quote_in_a_name_survives_a_filter() {
    let name = "Ann's \"weekly\" & $top=1";
    let filter = format!("name%20eq%20{}", ODataLiteral::new(name).encoded());
    let address = format!("https://contoso.crm.dynamics.com/workflows?$filter={filter}");
    let url = Url::parse(&address).unwrap();
    let pairs: Vec<_> = url.query_pairs().into_owned().collect();
    assert_eq!(
        pairs,
        [(
            "$filter".to_owned(),
            "name eq 'Ann''s \"weekly\" & $top=1'".to_owned()
        )]
    );
}
