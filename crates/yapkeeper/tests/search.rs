//! Drives `yapkeeper::search` over synthetic Claude Code and Codex histories
//! written into a tempdir, and checks which sessions each query finds.

#![forbid(unsafe_code)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;
use yapkeeper::{
    Availability, Catalog, DataDir, LeftOut, Listed, Listing, Query, Roots, Settings, hide,
    rebuild, search, unhide,
};

/// A fresh `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, Pi session directory and data
/// directory, each empty.
struct Histories {
    dir: TempDir,
}

impl Histories {
    fn new() -> Histories {
        Histories {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn roots(&self) -> Roots {
        Roots {
            claude: self.dir.path().join("claude"),
            codex: self.dir.path().join("codex"),
            pi: self.dir.path().join("pi"),
        }
    }

    fn data(&self) -> DataDir {
        DataDir::at(self.dir.path().join("data"))
    }

    fn search(&self, query: Query) -> Listing {
        search(&self.roots(), &self.data(), &query).unwrap()
    }

    /// The ids of the sessions `text` finds, in listing order.
    fn found(&self, text: &str) -> Vec<String> {
        ids(&self.search(Query::parse(text, &self.roots().providers())))
    }

    /// The ids of the sessions `text` finds with tool-level text included.
    fn found_with_tools(&self, text: &str) -> Vec<String> {
        ids(&self.search(Query::parse(text, &self.roots().providers()).including_tools(true)))
    }

    /// Checks that `catalog`, whatever it searched before, finds for `text`
    /// what a fresh catalog over the same index and preferences finds, and
    /// leaves out as many, tool-level text included when `tools` is true.
    fn assert_found_as_from_scratch(&self, catalog: &Catalog, text: &str, tools: bool) {
        let fresh = Catalog::open(&self.roots(), &self.data()).unwrap();
        let found = |catalog: &Catalog| -> (Vec<String>, LeftOut) {
            let query = catalog.parse(text).including_tools(tools);
            let found = catalog.search(&query).unwrap();
            let ids = found
                .sessions
                .iter()
                .map(|listed| listed.session.id.clone())
                .collect();
            (ids, found.left_out)
        };
        assert_eq!(found(catalog), found(&fresh), "{text:?}, tools {tools}");
    }

    /// Writes Claude Code session `id` as `records`, one per line.
    fn claude(&self, id: &str, records: &[Value]) -> PathBuf {
        let path = self
            .dir
            .path()
            .join("claude/projects/-synthetic-search")
            .join(format!("{id}.jsonl"));
        write_records(&path, records);
        path
    }

    /// Writes a subagent transcript of Claude Code session `session`.
    fn claude_subagent(&self, session: &str, agent: &str, records: &[Value]) {
        let path = self
            .dir
            .path()
            .join("claude/projects/-synthetic-search")
            .join(session)
            .join(format!("subagents/agent-{agent}.jsonl"));
        write_records(&path, records);
    }

    /// Writes Codex rollout `id`, its `session_meta` carrying `meta`'s fields,
    /// followed by `records` as `response_item` payloads.
    fn codex(&self, id: &str, meta: Value, records: &[Value]) {
        let path = self
            .dir
            .path()
            .join("codex/sessions/2026/10/22")
            .join(format!("rollout-2026-10-22T08-00-00-{id}.jsonl"));
        let mut payload = json!({ "id": id, "cwd": "/synthetic/search", "source": "cli" });
        payload
            .as_object_mut()
            .unwrap()
            .extend(meta.as_object().unwrap().clone());
        let mut lines = vec![json!({
            "timestamp": "2026-10-22T08:00:00Z",
            "type": "session_meta",
            "payload": payload,
        })];
        lines.extend(records.iter().map(|payload| {
            json!({
                "timestamp": "2026-10-22T08:00:01Z",
                "type": "response_item",
                "payload": payload,
            })
        }));
        write_records(&path, &lines);
    }
}

fn write_records(path: &Path, records: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lines: String = records.iter().map(|record| format!("{record}\n")).collect();
    fs::write(path, lines).unwrap();
}

fn ids(listing: &Listing) -> Vec<String> {
    listing
        .sessions
        .iter()
        .map(|listed| listed.session.id.clone())
        .collect()
}

/// A Claude Code record of `kind` (`user` or `assistant`) saying `content`.
fn said(kind: &str, content: Value) -> Value {
    json!({
        "type": kind,
        "message": { "content": content },
        "cwd": "/synthetic/search",
        "timestamp": "2026-10-20T10:00:00Z",
    })
}

fn prompt(text: &str) -> Value {
    said("user", json!(text))
}

fn reply(text: &str) -> Value {
    said("assistant", json!([{ "type": "text", "text": text }]))
}

/// A Claude Code record linking the session to pull request 42.
fn pr_link() -> Value {
    json!({ "type": "pr-link", "prNumber": 42, "timestamp": "2026-10-20T10:00:00Z" })
}

/// A Codex user message payload.
fn codex_prompt(text: &str) -> Value {
    json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": text }] })
}

const A: &str = "aaaaaaaa-0000-4000-8000-000000000301";
const B: &str = "aaaaaaaa-0000-4000-8000-000000000302";
const C: &str = "aaaaaaaa-0000-4000-8000-000000000303";
const D: &str = "aaaaaaaa-0000-4000-8000-000000000304";

#[test]
fn every_word_must_match_somewhere_in_the_session() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt("Why is this test flaky?"), reply("Add a retry.")],
    );
    histories.claude(
        B,
        &[
            prompt("Please retry the upload"),
            json!({ "type": "custom-title", "customTitle": "Flaky upload" }),
        ],
    );
    histories.claude(C, &[prompt("Another flaky test")]);
    histories.claude(D, &[prompt("Retry once more")]);

    let mut found = histories.found("flaky retry");
    found.sort();
    assert_eq!(found, [A, B]);
}

#[test]
fn one_and_two_character_words_match_like_longer_ones() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Port it to golang")]);
    histories.claude(B, &[prompt("Go further")]);
    histories.claude(C, &[prompt("Is this pr-42?")]);
    histories.claude(D, &[prompt("Nothing short here")]);

    let mut found = histories.found("go");
    found.sort();
    assert_eq!(found, [A, B]);
    assert_eq!(histories.found("G"), [B]);
    assert_eq!(histories.found("is pr"), [C]);
}

const CODEX: &str = "eeeeeeee-0000-7000-8000-000000000301";

#[test]
fn text_only_in_a_tool_call_is_found_only_with_tools() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Read the log"),
            said(
                "assistant",
                json!([{ "type": "tool_use", "name": "Read", "input": { "file_path": "/synthetic/zebra.log" } }]),
            ),
        ],
    );
    histories.codex(
        CODEX,
        json!({}),
        &[
            codex_prompt("List the files"),
            json!({ "type": "function_call", "name": "shell", "arguments": "{\"command\":[\"zebra\"]}", "call_id": "c1" }),
        ],
    );

    assert!(histories.found("zebra").is_empty());
    let mut found = histories.found_with_tools("zebra");
    found.sort();
    assert_eq!(found, [A, CODEX]);
}

#[test]
fn text_only_in_tool_output_is_found_only_with_tools() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Read the log"),
            said(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "okapi sighted" }]),
            ),
        ],
    );
    histories.codex(
        CODEX,
        json!({}),
        &[
            codex_prompt("List the files"),
            json!({ "type": "function_call_output", "call_id": "c1", "output": "okapi.txt" }),
        ],
    );

    assert!(histories.found("okapi").is_empty());
    let mut found = histories.found_with_tools("okapi");
    found.sort();
    assert_eq!(found, [A, CODEX]);
}

const CODEX_SUBAGENT: &str = "eeeeeeee-0000-7000-8000-000000000302";

#[test]
fn text_only_in_a_subagent_transcript_finds_its_parent_session_only_with_tools() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.claude_subagent(A, "x", &[prompt("Look for a narwhal"), reply("No narwhal")]);
    histories.codex(CODEX, json!({}), &[codex_prompt("Plan the migration")]);
    histories.codex(
        CODEX_SUBAGENT,
        json!({ "source": { "subagent": { "thread_spawn": { "parent_thread_id": CODEX } } } }),
        &[codex_prompt("Find the narwhal")],
    );

    assert!(histories.found("narwhal").is_empty());
    let mut found = histories.found_with_tools("narwhal");
    found.sort();
    assert_eq!(found, [A, CODEX]);
}

#[test]
fn titles_and_recaps_are_searched() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Plan the release"),
            json!({ "type": "custom-title", "customTitle": "Pelican launch" }),
        ],
    );
    histories.claude(
        B,
        &[
            prompt("Plan the migration"),
            json!({ "type": "system", "subtype": "away_summary", "content": "Moved the heron tables" }),
        ],
    );
    histories.codex(CODEX, json!({}), &[codex_prompt("Plan the rollout")]);
    fs::write(
        histories.dir.path().join("codex/session_index.jsonl"),
        format!(
            "{}\n",
            json!({ "id": CODEX, "thread_name": "Ibis rollout" })
        ),
    )
    .unwrap();

    assert_eq!(histories.found("pelican"), [A]);
    assert_eq!(histories.found("heron"), [B]);
    assert_eq!(histories.found("ibis"), [CODEX]);
}

#[test]
fn search_follows_files_that_grow_are_rewritten_or_disappear() {
    let histories = Histories::new();
    let path = histories.claude(A, &[prompt("Plan the release with care")]);
    histories.claude(B, &[prompt("Another plan")]);
    assert!(histories.found("wombat").is_empty());

    let grown = format!("{}\n", reply("A wombat appeared"));
    fs::File::options()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(grown.as_bytes())
        .unwrap();
    assert_eq!(histories.found("wombat"), [A]);

    // Shorter than what was read, so it is read again from the start.
    write_records(&path, &[prompt("Plan it")]);
    assert!(histories.found("wombat").is_empty());
    assert!(histories.found("care").is_empty());
    assert_eq!(histories.found("plan it"), [A]);

    fs::remove_file(&path).unwrap();
    assert!(histories.found("plan it").is_empty());
    assert_eq!(histories.found("plan"), [B]);
}

#[test]
fn words_that_are_full_text_syntax_match_literally() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt(r#"Quote "retry then OR and NEAR, a* and col:x"#)],
    );
    histories.claude(B, &[prompt("Retry or near any column x")]);

    for word in [r#""retry"#, "OR", "NEAR", "a*", "col:x", r#"""#] {
        let listing = search(
            &histories.roots(),
            &histories.data(),
            &Query::parse(word, &histories.roots().providers()),
        );
        assert_eq!(ids(&listing.unwrap()), [A], "{word}");
    }
}

#[test]
fn case_is_ignored_and_matched_beyond_ascii() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Échec du build")]);
    histories.claude(B, &[prompt("Encore un échec")]);
    histories.claude(C, &[prompt("ÉCHEC TOTAL")]);

    let sorted = |text: &str| {
        let mut found = histories.found(text);
        found.sort();
        found
    };
    assert_eq!(sorted("échec"), [A, B, C]);
    assert_eq!(sorted("Échec"), [A]);
    assert_eq!(sorted("ÉCHEC"), [C]);
    assert_eq!(sorted("éch"), [A, B, C]);
}

#[test]
fn search_after_rebuild_finds_the_same_sessions() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release"), reply("Use a canary")]);
    histories.claude(B, &[prompt("Plan the migration")]);
    histories.codex(CODEX, json!({}), &[codex_prompt("A canary rollout")]);
    let before = histories.found("canary");
    assert_eq!(before.len(), 2);

    rebuild(&histories.roots(), &histories.data()).unwrap();
    assert_eq!(histories.found("canary"), before);
}

#[test]
fn short_words_are_found_in_titles_recaps_and_messages() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Plan the release"),
            json!({ "type": "custom-title", "customTitle": "Go live" }),
        ],
    );
    histories.claude(
        B,
        &[
            prompt("Plan the release"),
            json!({ "type": "system", "subtype": "away_summary", "content": "Let it go" }),
        ],
    );
    histories.claude(C, &[prompt("Plan the release"), reply("GO when ready")]);
    histories.claude(D, &[prompt("Plan the release")]);

    for found in [Histories::found, Histories::found_with_tools] {
        assert_eq!(sorted(found(&histories, "go")), [A, B, C]);
        assert_eq!(found(&histories, "Go"), [A]);
        assert_eq!(found(&histories, "GO"), [C]);
    }
}

/// A Claude Code assistant record calling the Read tool on `file_path`.
fn read_call(file_path: &str) -> Value {
    said(
        "assistant",
        json!([{ "type": "tool_use", "name": "Read", "input": { "file_path": file_path } }]),
    )
}

#[test]
fn short_words_in_tool_text_are_found_only_with_tools() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Read the log"), read_call("/synthetic/Qz.log")]);
    histories.claude(
        B,
        &[
            prompt("Read the log"),
            said(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "Qz sighted" }]),
            ),
        ],
    );
    histories.claude(C, &[prompt("Plan the release")]);
    histories.claude_subagent(C, "x", &[prompt("Look for Qz")]);
    histories.claude(D, &[prompt("Read the log"), read_call("/synthetic/qz.log")]);

    for word in ["qz", "Qz"] {
        assert!(histories.found(word).is_empty(), "{word}");
    }
    assert_eq!(sorted(histories.found_with_tools("qz")), [A, B, C, D]);
    assert_eq!(sorted(histories.found_with_tools("Qz")), [A, B, C]);
}

#[test]
fn a_short_word_never_spans_two_messages() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Bring"), reply("only once")]);

    for found in [Histories::found, Histories::found_with_tools] {
        assert!(found(&histories, "go").is_empty());
        assert_eq!(found(&histories, "g"), [A]);
    }
}

#[test]
fn a_short_uppercase_word_matches_case_beyond_ascii() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Échec du build")]);
    histories.claude(B, &[prompt("Encore un échec")]);
    histories.claude(C, &[prompt("ÉCHEC TOTAL")]);

    assert_eq!(sorted(histories.found("É")), [A, C]);
    assert_eq!(sorted(histories.found("é")), [A, B, C]);
    assert_eq!(histories.found("ÉC"), [C]);
}

#[test]
fn short_words_follow_files_that_grow_are_rewritten_or_disappear() {
    let histories = Histories::new();
    let path = histories.claude(A, &[prompt("Plan the release")]);
    histories.claude(B, &[prompt("Another plan")]);
    assert!(histories.found("qz").is_empty());

    let grown = format!("{}\n", reply("A qz appeared"));
    fs::File::options()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(grown.as_bytes())
        .unwrap();
    assert_eq!(histories.found("qz"), [A]);

    // Shorter than what was read, so it is read again from the start.
    write_records(&path, &[prompt("Plan it")]);
    assert!(histories.found("qz").is_empty());

    write_records(&path, &[prompt("Plan it"), reply("A qz again")]);
    assert_eq!(histories.found("qz"), [A]);
    fs::remove_file(&path).unwrap();
    assert!(histories.found("qz").is_empty());
}

#[test]
fn a_negated_short_word_leaves_out_its_sessions() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Use qz here")]);
    histories.claude(B, &[prompt("Read the log"), read_call("/synthetic/qz.log")]);
    histories.claude(C, &[prompt("Plan the release")]);

    assert_eq!(sorted(histories.found("!qz")), [B, C]);
    assert_eq!(histories.found_with_tools("!qz"), [C]);
}

/// A Claude Code prompt recorded in `cwd`.
fn prompt_in(cwd: &str, text: &str) -> Value {
    prompt_at(cwd, "2026-10-20T10:00:00Z", text)
}

/// A Claude Code prompt recorded in `cwd` at `timestamp`.
fn prompt_at(cwd: &str, timestamp: &str, text: &str) -> Value {
    json!({
        "type": "user",
        "message": { "content": text },
        "cwd": cwd,
        "timestamp": timestamp,
    })
}

const MAIN: &str = "eeeeeeee-0000-7000-8000-000000000311";
const WORKTREE: &str = "aaaaaaaa-0000-4000-8000-000000000311";
const SCRATCH: &str = "aaaaaaaa-0000-4000-8000-000000000312";

/// Orphaned sessions whose places are inferred: the `acme-api` main
/// checkout (from its recorded remote), its `billing-retry` worktree (from
/// the folder layout) and a `scratch/notes` folder.
fn places() -> Histories {
    let histories = Histories::new();
    histories.codex(
        MAIN,
        json!({
            "cwd": "/synthetic/acme-api",
            "git": { "repository_url": "git@example.com:acme/acme-api.git" },
        }),
        &[codex_prompt("Tidy the main checkout")],
    );
    histories.claude(
        WORKTREE,
        &[prompt_in(
            "/synthetic/acme-api.wt/billing-retry",
            "Retry the billing job",
        )],
    );
    histories.claude(
        SCRATCH,
        &[prompt_in("/synthetic/scratch/notes", "Jot some notes")],
    );
    histories
}

/// What `found` gives, sorted, for tests that don't check order.
fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[test]
fn at_a_project_finds_its_main_checkout_and_worktrees_and_at_a_worktree_only_that_one() {
    let histories = places();

    assert_eq!(sorted(histories.found("@acme-api")), [WORKTREE, MAIN]);
    assert_eq!(histories.found("@acme-api:billing-retry"), [WORKTREE]);
    assert_eq!(
        sorted(histories.found("@ACME-API")),
        sorted(histories.found("@acme-api"))
    );
}

#[test]
fn at_any_part_of_the_path_finds_a_folder_and_negated_leaves_it_out() {
    let histories = places();

    assert_eq!(histories.found("@scratch"), [SCRATCH]);
    assert_eq!(sorted(histories.found("!@scratch")), [WORKTREE, MAIN]);
}

#[test]
fn a_provider_filter_keeps_or_leaves_out_that_providers_sessions() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.claude(B, &[prompt("Ask codex for a second opinion")]);
    histories.codex(CODEX, json!({}), &[codex_prompt("Plan the rollout")]);

    assert_eq!(histories.found("#codex"), [CODEX]);
    assert_eq!(histories.found("#Codex"), [CODEX]);
    assert_eq!(sorted(histories.found("#claude")), [A, B]);
    for text in ["!codex", "!Codex", "not:codex"] {
        assert_eq!(sorted(histories.found(text)), [A, B], "{text}");
    }
    assert_eq!(histories.found("codex"), [B]);
}

#[test]
fn an_unknown_provider_or_state_finds_nothing_and_negated_excludes_nothing() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.codex(CODEX, json!({}), &[codex_prompt("Plan the rollout")]);

    for text in ["#pi", "is:bogus"] {
        assert!(histories.found(text).is_empty(), "{text}");
    }
    for text in ["!#pi", "!is:bogus"] {
        assert_eq!(sorted(histories.found(text)), [A, CODEX], "{text}");
    }
}

/// A live directory outside any temp folder: this crate's own.
const LIVE: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn is_orphaned_finds_sessions_whose_directory_is_gone() {
    let histories = Histories::new();
    histories.claude(A, &[prompt_in(LIVE, "Work that is still here")]);
    histories.claude(B, &[prompt_in("/synthetic/gone", "Work that is gone")]);

    assert_eq!(histories.found("is:orphaned"), [B]);
}

#[test]
fn is_temp_finds_sessions_in_a_system_temp_folder() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt_in("/tmp/yapkeeper-synthetic-scratch", "Try it out")],
    );
    histories.claude(B, &[prompt_in("/synthetic/kept", "Keep this")]);

    assert_eq!(histories.found("is:temp"), [A]);
}

#[test]
fn is_git_finds_checkouts_and_worktrees_and_is_folder_the_rest() {
    let histories = places();

    assert_eq!(sorted(histories.found("is:git")), [WORKTREE, MAIN]);
    assert_eq!(histories.found("is:folder"), [SCRATCH]);
}

#[test]
fn is_worktree_finds_linked_worktrees_and_not_worktree_the_rest() {
    let histories = places();

    assert_eq!(histories.found("is:worktree"), [WORKTREE]);
    assert_eq!(sorted(histories.found("not:worktree")), [SCRATCH, MAIN]);
    assert_eq!(sorted(histories.found("!worktree")), [SCRATCH, MAIN]);
}

#[test]
fn is_pr_finds_sessions_with_a_linked_pull_request() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Open the pull request"), pr_link()]);
    histories.claude(B, &[prompt("No pull request here")]);

    assert_eq!(histories.found("is:pr"), [A]);
    assert_eq!(histories.found("IS:PR"), [A]);
}

#[test]
fn is_recap_finds_sessions_with_a_recap() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Plan the migration"),
            json!({ "type": "system", "subtype": "away_summary", "content": "Moved the tables" }),
        ],
    );
    histories.claude(B, &[prompt("Plan the release")]);

    assert_eq!(histories.found("is:recap"), [A]);
}

/// The ids of `listed`, as `hide` and `unhide` give them back.
fn ids_of(listed: &[Listed]) -> Vec<String> {
    listed
        .iter()
        .map(|listed| listed.session.id.clone())
        .collect()
}

#[test]
fn a_hidden_session_is_found_only_with_is_hidden() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.codex(CODEX, json!({}), &[codex_prompt("Plan the rollout")]);

    // Both sessions ran in a directory that no longer exists.
    let hidden = hide(&histories.roots(), &histories.data(), A).unwrap();
    assert_eq!(ids_of(&hidden), [A]);
    assert!(hidden[0].hidden);

    assert_eq!(histories.found(""), [CODEX]);
    assert!(histories.found("release").is_empty());
    assert_eq!(histories.found("is:hidden"), [A]);
    assert_eq!(histories.found("is:hidden release"), [A]);
    assert_eq!(histories.found("!is:hidden"), [CODEX]);
    assert_eq!(histories.found("not:hidden"), [CODEX]);
}

#[test]
fn unhiding_brings_a_session_back() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.claude(B, &[prompt("Plan the rollout")]);
    hide(&histories.roots(), &histories.data(), A).unwrap();
    // Hiding twice is the same as hiding once.
    hide(&histories.roots(), &histories.data(), A).unwrap();

    let shown = unhide(&histories.roots(), &histories.data(), A).unwrap();
    assert_eq!(ids_of(&shown), [A]);
    assert!(!shown[0].hidden);
    assert_eq!(sorted(histories.found("")), [A, B]);
    assert!(histories.found("is:hidden").is_empty());
}

#[test]
fn hide_and_unhide_give_back_the_location_a_listing_shows() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt_in("/tmp/yapkeeper-synthetic-scratch", "Try it out")],
    );

    let hidden = hide(&histories.roots(), &histories.data(), A).unwrap();
    assert_eq!(ids_of(&hidden), [A]);
    assert!(hidden[0].hidden);
    assert!(hidden[0].location.temp);
    assert_eq!(hidden[0].location.availability, Availability::Orphaned);
    let listed = histories.search(Query::parse(
        "is:hidden is:temp",
        &histories.roots().providers(),
    ));
    assert_eq!(listed.sessions.len(), 1);
    assert_eq!(hidden[0].location, listed.sessions[0].location);

    let shown = unhide(&histories.roots(), &histories.data(), A).unwrap();
    assert_eq!(ids_of(&shown), [A]);
    assert!(!shown[0].hidden);
    assert_eq!(shown[0].location, hidden[0].location);
}

#[test]
fn hides_survive_deleting_or_rebuilding_the_index() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.claude(B, &[prompt("Plan the rollout")]);
    hide(&histories.roots(), &histories.data(), A).unwrap();

    rebuild(&histories.roots(), &histories.data()).unwrap();
    assert_eq!(histories.found(""), [B]);
    fs::remove_file(histories.data().index()).unwrap();
    assert_eq!(histories.found(""), [B]);
    assert_eq!(histories.found("is:hidden"), [A]);
}

#[test]
fn an_unknown_id_hides_and_unhides_nothing() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);

    let unknown = "aaaaaaaa-0000-4000-8000-000000000399";
    assert!(
        hide(&histories.roots(), &histories.data(), unknown)
            .unwrap()
            .is_empty()
    );
    assert!(
        unhide(&histories.roots(), &histories.data(), unknown)
            .unwrap()
            .is_empty()
    );
    assert_eq!(histories.found(""), [A]);
}

#[test]
fn a_negated_state_or_word_leaves_out_the_sessions_it_names() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Open the pull request"), pr_link()]);
    histories.claude(B, &[prompt_in(LIVE, "Edit the temp settings")]);
    histories.claude(
        C,
        &[prompt_in("/tmp/yapkeeper-synthetic-scratch", "Try it out")],
    );
    histories.claude(D, &[prompt_in(LIVE, "Why is this test flaky?")]);

    // C is temp, so only queries with `is:temp` can find it.
    assert_eq!(sorted(histories.found("!is:pr")), [B, D]);
    assert_eq!(sorted(histories.found("is:temp !is:pr")), [C]);
    assert_eq!(sorted(histories.found("not:orphaned")), [B, D]);
    assert_eq!(sorted(histories.found("!temp")), [A, B, D]);
    assert!(histories.found("is:temp !temp").is_empty());
    assert_eq!(sorted(histories.found("!flaky")), [A, B]);
    assert_eq!(sorted(histories.found("is:temp !flaky")), [C]);
}

#[test]
fn a_negated_word_only_in_tool_output_excludes_only_with_tools() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Plan the release")]);
    histories.claude(
        B,
        &[
            prompt("Run the tests"),
            said(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "1 flaky test" }]),
            ),
        ],
    );

    assert_eq!(sorted(histories.found("!flaky")), [A, B]);
    assert_eq!(histories.found_with_tools("!flaky"), [A]);
}

#[test]
fn is_and_pr_with_a_space_are_two_words_not_a_state() {
    let histories = Histories::new();
    histories.claude(A, &[prompt("Start this is a pr review")]);
    histories.claude(B, &[prompt("Open the pull request"), pr_link()]);

    assert_eq!(histories.found("is pr"), [A]);
}

#[test]
fn words_and_filters_must_all_match() {
    let histories = places();
    histories.codex(
        CODEX,
        json!({
            "cwd": "/synthetic/acme-api",
            "git": { "repository_url": "git@example.com:acme/acme-api.git" },
        }),
        &[codex_prompt("Retry the failed upload")],
    );
    histories.codex(
        CODEX_SUBAGENT,
        json!({ "cwd": "/synthetic/scratch/notes" }),
        &[codex_prompt("Retry somewhere else")],
    );

    // WORKTREE says retry in acme-api but is Claude Code; MAIN is Codex in
    // acme-api but never says retry.
    assert_eq!(histories.found("retry @acme-api #codex"), [CODEX]);
}

#[test]
fn temp_sessions_are_left_out_unless_the_query_asks_for_them() {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt_in("/tmp/yapkeeper-synthetic-scratch", "Try it out")],
    );
    histories.claude(B, &[prompt_in("/synthetic/kept", "Try it for real")]);

    assert_eq!(histories.found(""), [B]);
    assert_eq!(histories.found("try"), [B]);
    assert_eq!(histories.found("is:temp"), [A]);
    assert_eq!(histories.found("try is:temp"), [A]);
}

#[test]
fn orphaned_sessions_come_after_the_rest_each_group_most_recent_first() {
    let histories = Histories::new();
    histories.claude(A, &[prompt_at(LIVE, "2026-10-01T10:00:00Z", "Oldest live")]);
    histories.claude(B, &[prompt_at(LIVE, "2026-10-02T10:00:00Z", "Newer live")]);
    histories.claude(
        C,
        &[prompt_at(
            "/synthetic/gone",
            "2026-10-20T10:00:00Z",
            "Newest gone",
        )],
    );
    histories.claude(
        D,
        &[prompt_at(
            "/synthetic/gone",
            "2026-10-10T10:00:00Z",
            "Older gone",
        )],
    );

    assert_eq!(histories.found(""), [B, A, C, D]);
}

/// Sessions with text in titles, prompts, replies, tool output and a
/// subagent, for checking that a query of several words finds exactly
/// what its words find one at a time.
fn mixed() -> Histories {
    let histories = Histories::new();
    histories.claude(
        A,
        &[
            prompt("Run the database migration"),
            reply("The migration needs a retry"),
            said(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "rollback ok" }]),
            ),
        ],
    );
    histories.claude(
        B,
        &[
            prompt("Retry the upload"),
            json!({ "type": "custom-title", "customTitle": "Database upload" }),
        ],
    );
    histories.claude(C, &[prompt("Go plan the migration")]);
    histories.claude_subagent(C, "x", &[prompt("Look at the rollback")]);
    histories.claude(D, &[prompt("Nothing in common at all")]);
    histories
}

/// The ids every one of `terms` finds when searched alone with `found`,
/// sorted.
fn found_by_each(
    histories: &Histories,
    found: fn(&Histories, &str) -> Vec<String>,
    terms: &[&str],
) -> Vec<String> {
    let mut all = found(histories, "");
    for term in terms {
        let matched = found(histories, term);
        all.retain(|id| matched.contains(id));
    }
    sorted(all)
}

#[test]
fn a_query_finds_exactly_what_its_words_find_one_at_a_time() {
    let histories = mixed();
    let queries: &[&[&str]] = &[
        &["database", "zzzzzz", "migration"],
        &["zzzzzz", "m"],
        &["migration", "r"],
        &["database", "m"],
        &["migration", "retry", "go"],
        &["database", "up", "!retry"],
        &["migration", "!go", "!zzzzzz"],
        &["rollback", "migration"],
        &["rollback", "not:plan", "a"],
        &["!rollback", "the"],
    ];
    let without_tools: fn(&Histories, &str) -> Vec<String> = Histories::found;
    for found in [without_tools, Histories::found_with_tools] {
        for terms in queries {
            let text = terms.join(" ");
            assert_eq!(
                sorted(found(&histories, &text)),
                found_by_each(&histories, found, terms),
                "{text:?}"
            );
        }
    }
}

/// Sessions that `flaky`, `retry`, `test` and `upload` tell apart, in titles,
/// messages and tool calls, with a pull request, a temp folder and a
/// second provider.
fn typed_over() -> Histories {
    let histories = Histories::new();
    histories.claude(
        A,
        &[prompt("Why is this test flaky?"), reply("Add a Retry.")],
    );
    histories.claude(
        B,
        &[
            prompt("Please retry the upload"),
            json!({ "type": "custom-title", "customTitle": "Flaky upload" }),
            pr_link(),
        ],
    );
    histories.claude(
        C,
        &[
            prompt("Another flaky test"),
            said(
                "assistant",
                json!([{ "type": "tool_use", "name": "Read", "input": { "file_path": "/synthetic/retry.log" } }]),
            ),
        ],
    );
    histories.claude(
        D,
        &[prompt_in(
            "/tmp/yapkeeper-synthetic-scratch",
            "Retry the flaky one",
        )],
    );
    histories.codex(CODEX, json!({}), &[codex_prompt("flaky retry in codex")]);
    histories
}

#[test]
fn a_query_typed_on_from_the_last_finds_what_a_search_from_scratch_finds() {
    let histories = typed_over();
    let catalog = Catalog::open(&histories.roots(), &histories.data()).unwrap();
    let typed = [
        // Words growing, then words added.
        "f",
        "fl",
        "fla",
        "flak",
        "flaky",
        "flaky ",
        "flaky r",
        "flaky retry",
        // Excluded words added, growing and shrinking.
        "flaky !",
        "flaky !t",
        "flaky !te",
        "flaky !test",
        "flaky !test !u",
        "flaky !test !upload",
        "flaky !test !u",
        // Words that start, come to or stop matching case.
        "r",
        "re",
        "Re",
        "Ret",
        "Retry",
        "Retry f",
        "Retry",
        "retry",
        "retry F",
        // Filters typed out, completed and negated.
        "flaky",
        "flaky #",
        "flaky #c",
        "flaky #claude",
        "flaky #claude is:",
        "flaky #claude is:pr",
        "flaky #claude !is:pr",
        "flaky #codex",
        "flaky is:temp",
        // Deleting back, clearing, and a word that becomes a filter.
        "flaky retry",
        "flaky retr",
        "flaky",
        "fla",
        "",
        "is",
        "is:",
        "is:pr",
        "",
        "x",
        "xq",
        "xq flaky",
        "flaky",
    ];
    for text in typed {
        histories.assert_found_as_from_scratch(&catalog, text, false);
    }
}

#[test]
fn changing_tools_hides_or_settings_finds_what_a_search_from_scratch_finds() {
    let histories = typed_over();
    let mut catalog = Catalog::open(&histories.roots(), &histories.data()).unwrap();

    histories.assert_found_as_from_scratch(&catalog, "retry", false);
    histories.assert_found_as_from_scratch(&catalog, "retry", true);
    histories.assert_found_as_from_scratch(&catalog, "retry", false);
    histories.assert_found_as_from_scratch(&catalog, "retry.", true);

    histories.assert_found_as_from_scratch(&catalog, "flaky", false);
    let found = catalog.search(&Query::default()).unwrap().sessions;
    let a = found.iter().find(|listed| listed.session.id == A).unwrap();
    let a = a.session.clone();
    catalog.set_hidden(&a, true).unwrap();
    histories.assert_found_as_from_scratch(&catalog, "flaky", false);
    histories.assert_found_as_from_scratch(&catalog, "flaky is:hidden", false);
    catalog.set_hidden(&a, false).unwrap();
    histories.assert_found_as_from_scratch(&catalog, "flaky is:hidden", false);
    histories.assert_found_as_from_scratch(&catalog, "flaky", false);

    let settings = Settings {
        hide_temp: false,
        ..catalog.settings()
    };
    catalog.set_settings(settings).unwrap();
    histories.assert_found_as_from_scratch(&catalog, "flaky", false);
}

#[test]
fn the_best_match_comes_before_newer_sessions() {
    let histories = Histories::new();
    let title = |text: &str| json!({ "type": "custom-title", "customTitle": text });
    let at = |text: &str, day: u8| {
        let mut record = prompt(text);
        record["timestamp"] = json!(format!("2026-10-{day:02}T10:00:00Z"));
        record
    };
    // Oldest first, and each matches better than every one after it.
    histories.claude(A, &[at("Start", 1), title("Flaky test and fix CI")]);
    histories.claude(B, &[at("Start and fix", 2), title("The flaky CI test")]);
    histories.claude(
        C,
        &[at("That flaky test and fix ci, please", 3), title("Notes")],
    );
    histories.claude(
        D,
        &[
            at("that ci test is flaky, fix it and rest", 4),
            title("Other"),
        ],
    );

    assert_eq!(histories.found("flaky test and Fix"), Vec::<String>::new());
    assert_eq!(histories.found("flaky test and fix"), [A, B, C, D]);
    // `that` is in neither title, and case only decides what matches.
    assert_eq!(histories.found("that flaky test and fix ci"), [C, D]);
    assert_eq!(histories.found("and"), [A, D, C, B]);
}
