//! Exercise SQL selection using independently packaged providers in the real session.

use super::*;
use nanobug::vim::{Action as VimAction, Register, Vim};
use std::{collections::BTreeMap, fmt::Write as _};

/// Build a SQL plugin fixture with a distinctive completion and formatting result.
fn sql_bundle(root: &Path, dialect: &str, extension: &str, keyword: &str) -> PathBuf {
    // Model published independent releases. New names or versions must declare profiles.
    let name = match dialect {
        "postgresql" => "PostgreSQL",
        "tsql" => "T-SQL",
        _ => panic!("missing archived fixture {dialect}"),
    };
    let archive = root.join(format!("{dialect}.zip"));
    let manifest = format!(
        r#"name = "{name}"
id = "{dialect}"
version = "0.2.4"
permissions = ["read_document", "edit_document"]
[engines]
nanobug = "^0.1.0"
[[modules]]
id = "language"
wasm = "main.wasm"
rule = "detect.js"
provides = ["document", "complete", "format"]
document_extensions = ["sql", "{extension}"]
"#
    );
    let output = serde_json::json!({
        "completion_items": [
            { "label": keyword, "edit": { "start": 0, "end": 0, "text": keyword } }
        ],
        "edits": [
            { "start": 0, "end": 8, "text": format!("SELECT 1; -- {dialect}") }
        ]
    });
    bundle_guest(
        &archive,
        &manifest,
        "return true;",
        &output.to_string(),
        false,
    );
    archive
}

/// Parse a real Ex command as entered in the editor.
fn ex(command: &str) -> VimAction {
    let mut vim = Vim::new(nanobug::document::Document::new(""));
    let mut register = Register::default();
    register
        .input_mappings()
        .set_profile_commands(["sqldialect".into()]);
    for character in command.chars() {
        vim.key(&character.to_string(), &mut register);
    }
    vim.key("Enter", &mut register)
}

/// Resolve the name and scope the workspace receives from a dialect Ex command.
fn dialect_command(command: &str) -> (bool, String) {
    let action = ex(command);
    let VimAction::LanguageProfile {
        buffer_only, name, ..
    } = action
    else {
        panic!("Unexpected Ex action {action:?}");
    };
    (buffer_only, name)
}

/// Resolve the directory containing the independently built language packages.
fn release_archives() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::env::var_os("NANOBUG_LANGUAGE_ARCHIVES")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("dist/language-plugins"))
}

/// Find independent dialect packages retained outside the current release directory.
fn legacy_release_archives() -> PathBuf {
    std::env::var_os("NANOBUG_LEGACY_SQL_ARCHIVES")
        .map(PathBuf::from)
        .unwrap_or_else(release_archives)
}

/// Use the same installed dialect and project for a different feature module.
fn feature_module(key: &Key, module: &str) -> Key {
    let mut feature = key.clone();
    feature.instance.module = module.into();
    feature
}

/// Install the unified release archive through the same path as an ordinary ZIP.
fn install_unified(editor: &Session) -> Key {
    let namespace = install(
        editor,
        release_archives().join("nanobug-sql-plugin.zip"),
        "0.2.1",
    );
    Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "document".into(),
        },
    }
}

/// Request completion at the marker in a SQL fixture and return its edit candidates.
fn sql_completion(
    editor: &Session,
    owner: &Key,
    project: &mut Project,
    opening: u64,
    fixture: (&str, &str, &str),
) -> Vec<nanobug_plugin_sdk::language::Completion> {
    let (dialect, file, marked) = fixture;
    let (before, after) = marked.split_once('¦').expect("SQL cursor marker");
    project.document = Some(Arc::new(DocumentSnapshot {
        opening,
        revision: 0,
        path: Some(project.root.join(file)),
        text: format!("{before}{after}"),
    }));
    let overrides = if file.ends_with(".sql") && dialect != "generic" {
        BTreeMap::from([(project.id, dialect.to_owned())])
    } else {
        BTreeMap::new()
    };
    editor.projects_with_profiles(Some(project.id), vec![project.clone()], overrides);
    let provider = feature_module(owner, dialect);
    wait(editor, |view| {
        view.active_profiles
            .get(&project.id)
            .is_some_and(|selection| selection.opening == opening && selection.id == dialect)
            && view.modules.get(&provider) == Some(&State::Ready)
    });
    request(
        editor,
        &provider,
        PluginEvent::Complete {
            offset: before.len(),
        },
    )
    .unwrap()
    .output
    .completion_items
}

/// Upgrade an installed unified SQL provider and complete through its existing namespace.
#[test]
#[ignore = "requires the previous and updated unified SQL release ZIPs"]
fn unified_sql_upgrades_completion_from_the_previous_release() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let previous = PathBuf::from(
        std::env::var_os("NANOBUG_SQL_PREVIOUS_ARCHIVE").expect("previous unified SQL release ZIP"),
    );
    let namespace = install(&editor, previous, "0.1.0");
    let mut project = project(temp.path(), 1);
    let owner = Key {
        namespace,
        instance: Instance {
            project: project.id,
            module: "document".into(),
        },
    };
    let fixture = ("generic", "upgrade.sql", "SELECT coale¦");
    assert!(sql_completion(&editor, &owner, &mut project, 1, fixture).is_empty());

    assert_eq!(install_unified(&editor), owner);
    wait(&editor, |view| {
        view.installed.len() == 1 && !view.installed[0].pending_takeover
    });
    let candidates = sql_completion(&editor, &owner, &mut project, 1, fixture);
    assert!(candidates.iter().any(|item| item.label == "COALESCE"));
}

/// Check the missing function names identified in real-package completion queries.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_completes_common_and_dialect_functions() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    for (index, (dialect, path, sql, expected)) in [
        ("generic", "common.sql", "SELECT coale¦", "COALESCE"),
        (
            "postgresql",
            "report.pgsql",
            "SELECT date_tr¦",
            "DATE_TRUNC",
        ),
        (
            "postgresql",
            "report.pgsql",
            "SELECT jsonb_b¦",
            "JSONB_BUILD_OBJECT",
        ),
        ("sqlite", "cache.sql", "SELECT strft¦", "STRFTIME"),
        ("tsql", "report.tsql", "SELECT try_ca¦", "TRY_CAST"),
    ]
    .into_iter()
    .enumerate()
    {
        let candidates = sql_completion(
            &editor,
            &owner,
            &mut project,
            index as u64 + 1,
            (dialect, path, sql),
        );
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.label == expected),
            "{dialect}: {expected}"
        );
    }
}

/// Keep SQL completion out of literal and comment text, including incomplete input.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_respects_lexical_context() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    for (index, fixture) in [
        ("generic", "common.sql", "-- sel¦\nSELECT 1;"),
        (
            "postgresql",
            "report.pgsql",
            "/* outer /* nested */ sel¦ */",
        ),
        ("postgresql", "report.pgsql", "SELECT 'it''s sel¦';"),
        ("postgresql", "report.pgsql", "SELECT $tag$sel¦$tag$;"),
        ("postgresql", "report.pgsql", r"SELECT E'escaped\' sel¦';"),
        ("sqlite", "cache.sql", "SELECT 'sel¦"),
        ("tsql", "report.tsql", "SELECT N'sel¦';"),
        ("mysql", "common.sql", "# comment sel¦"),
        ("mysql", "common.sql", "SELECT \"sel¦\";"),
    ]
    .into_iter()
    .enumerate()
    {
        let candidates = sql_completion(&editor, &owner, &mut project, index as u64 + 1, fixture);
        assert!(candidates.is_empty(), "{fixture:?}");
    }
    let candidates = sql_completion(
        &editor,
        &owner,
        &mut project,
        20,
        ("postgresql", "report.pgsql", "-- 中文\n  sel¦ect_extra 1;"),
    );
    let selection = candidates
        .iter()
        .find(|candidate| candidate.label == "SELECT")
        .unwrap();
    let mut text = "-- 中文\n  select_extra 1;".to_owned();
    text.replace_range(
        selection.edit.start..selection.edit.end,
        &selection.edit.text,
    );
    assert_eq!(text, "-- 中文\n  SELECT 1;");
}

/// Complete tables and columns from unsaved SQL, with statement-local CTEs and aliases.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_completes_local_objects_in_scope() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    for (index, (dialect, path, sql, expected)) in [
        ("postgresql", "report.pgsql", "CREATE TABLE demo_orders (order_id bigint, total numeric(9, 2));\nSELECT * FROM demo_o¦", Some("demo_orders")),
        ("postgresql", "report.pgsql", "CREATE TABLE demo_orders (order_id bigint, total integer);\nSELECT o.tot¦ FROM demo_orders AS o;", Some("total")),
        ("postgresql", "report.pgsql", "WITH recent_orders AS (SELECT 8 AS total) SELECT * FROM recent_o¦", Some("recent_orders")),
        ("sqlite", "report.sql", "WITH recent (amount, city) AS (VALUES (8, 'a')) SELECT r.am¦ FROM recent r;", Some("amount")),
        ("postgresql", "report.pgsql", "SELECT o.tot¦ FROM (SELECT 8 AS total, 1 AS other) AS o;", Some("total")),
        ("postgresql", "report.pgsql", "CREATE TABLE public.demo_orders (total integer);\nCREATE TABLE archive.demo_old (total integer);\nSELECT * FROM public.demo_o¦", Some("demo_orders")),
        ("tsql", "report.tsql", "CREATE TABLE [Sales Ledger] ([Order Total] int); SELECT s.[Order T¦] FROM [Sales Ledger] AS s;", Some("[Order Total]")),
        ("postgresql", "report.pgsql", "CREATE TABLE demo_orders (total integer); SELECT tot¦ FROM demo_orders;", Some("total")),
        ("postgresql", "report.pgsql", "WITH recent_orders AS (SELECT 8 AS total) SELECT 1; SELECT * FROM recent_o¦", None),
        ("postgresql", "report.pgsql", "SELECT o.sel¦ FROM unknown_orders AS o;", None),
    ]
    .into_iter()
    .enumerate()
    {
        let candidates = sql_completion(&editor, &owner, &mut project, index as u64 + 1, (dialect, path, sql));
        let labels: Vec<_> = candidates.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, expected.into_iter().collect::<Vec<_>>(), "{dialect}: {sql}");
        if let Some(candidate) = candidates.first().filter(|_| dialect == "tsql") {
            let mut updated = sql.replace('¦', "");
            updated.replace_range(candidate.edit.start..candidate.edit.end, &candidate.edit.text);
            assert!(updated.contains("SELECT s.[Order Total] FROM"), "{updated}");
        }
    }
}

/// Exercise the packaged guest on a large migration under the document transfer limit.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_completes_near_the_document_size_limit() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    let mut sql = String::new();
    for id in 0..1450 {
        writeln!(
            sql,
            "CREATE TABLE example_order_{id} (customer_id bigint, total numeric(9, 2));"
        )
        .unwrap();
    }
    sql.push_str("SELECT o.tot¦ FROM example_order_0 o;");
    assert!((100 * 1024..120 * 1024).contains(&sql.len()));
    let candidates = sql_completion(
        &editor,
        &owner,
        &mut project,
        1,
        ("postgresql", "migration.pgsql", &sql),
    );
    assert_eq!(candidates[0].label, "total");
}

/// Set or clear the saved `dialect` for the fixture's project through the host.
fn save_dialect(editor: &Session, dialect: Option<&str>) -> Result<(), String> {
    let (reply, result) = async_channel::bounded(1);
    editor
        .send(Action::SetProjectProfile {
            owner: "sql".into(),
            project: 1,
            profile: dialect.map(str::to_owned),
            reply,
        })
        .unwrap();
    result.recv_blocking().unwrap()
}

/// Drive the unified guest with real saved and buffer choices and verify its offline vocabulary.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_uses_all_dialects_and_restores_project_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let editor = session(&profile, false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(project.root.join("default.sql")),
        text: "SHOW".into(),
    }));
    editor.projects(Some(1), vec![project.clone()]);
    wait(&editor, |view| view.active_profiles.contains_key(&1));
    save_dialect(&editor, Some("mysql")).unwrap();
    let default = |editor: &Session| {
        wait(editor, |view| {
            view.active_profiles
                .get(&1)
                .is_some_and(|selection| selection.id == "mysql" && selection.opening == 1)
                && view.modules.get(&feature_module(&owner, "mysql")) == Some(&State::Ready)
        })
    };
    default(&editor);
    assert!(save_dialect(&editor, Some("unknown")).is_err());
    let first = project.document.as_ref().unwrap().clone();
    for (revision, (id, prefix, term)) in [
        ("access-sql", "TRA", "TRANSFORM"),
        ("clickhouse", "PREWH", "PREWHERE"),
        ("databricks-sql", "OPTIM", "OPTIMIZE"),
        ("db2", "OPTI", "OPTIMIZE FOR"),
        ("duckdb", "QUAL", "QUALIFY"),
        ("googlesql", "UNN", "UNNEST"),
        ("h2", "SCRIP", "SCRIPT TO"),
        ("mariadb", "REPLA", "REPLACE INTO"),
        ("mysql", "SHOW", "SHOW TABLES"),
        ("oracle-sql", "ROWNU", "ROWNUM"),
        ("postgresql", "RETUR", "RETURNING"),
        ("snowflake", "QUAL", "QUALIFY"),
        ("sqlite", "PRA", "PRAGMA"),
        ("tsql", "G", "GO"),
    ]
    .into_iter()
    .enumerate()
    {
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: 2,
            revision: revision as u64,
            path: Some(project.root.join("override.sql")),
            text: prefix.into(),
        }));
        editor.projects_with_profiles(
            Some(1),
            vec![project.clone()],
            BTreeMap::from([(1, id.to_owned())]),
        );
        let complete = feature_module(&owner, id);
        wait(&editor, |view| {
            view.active_profiles
                .get(&1)
                .is_some_and(|selection| selection.id == id && selection.opening == 2)
                && view.modules.get(&complete) == Some(&State::Ready)
        });
        let output = request(
            &editor,
            &complete,
            PluginEvent::Complete {
                offset: prefix.len(),
            },
        )
        .unwrap()
        .output;
        assert!(
            output
                .completion_items
                .iter()
                .any(|item| item.label == term),
            "{id}: {term}"
        );
    }
    project.document = Some(first);
    editor.projects(Some(1), vec![project.clone()]);
    default(&editor);
    drop(editor);
    let reopened = session(&profile, false);
    reopened.projects(Some(1), vec![project]);
    default(&reopened);
    save_dialect(&reopened, None).unwrap();
    wait(&reopened, |view| {
        view.active_profiles
            .get(&1)
            .is_some_and(|selection| selection.id == "generic")
    });
}

/// Open files in a mixed project and verify each precedence level through the session view.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_routes_mixed_directories_and_renames() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let _owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    let config = project.root.join(".nb/plugin-setting");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("sql.toml"),
        r#"
[dialectByDirectory]
"migrations/postgres" = "postgresql"
"migrations/postgres/fixture" = "sqlite"
"queries/tsql" = "tsql"
"queries/invalid" = "unknown"
"../outside" = "tsql"
"#,
    )
    .unwrap();
    let check = |project: &mut Project, path: &str, override_id: Option<&str>, expected: &str| {
        let full = project.root.join(path);
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: 1,
            revision: 0,
            path: Some(full.clone()),
            text: "SELECT 1;".into(),
        }));
        editor.projects_with_profiles(
            Some(1),
            vec![project.clone()],
            override_id
                .into_iter()
                .map(|id| (1, id.to_owned()))
                .collect(),
        );
        let view = wait(&editor, |view| {
            view.active_profiles
                .get(&1)
                .is_some_and(|selection| selection.path == full)
        });
        assert_eq!(view.active_profiles[&1].id, expected, "{path}");
        assert!(view.active_profiles[&1].directory_warning.is_some());
    };
    check(
        &mut project,
        "migrations/postgres/sample.sql",
        None,
        "postgresql",
    );
    save_dialect(&editor, Some("mysql")).unwrap();
    check(
        &mut project,
        "migrations/postgres/fixture/sample.SQL",
        None,
        "sqlite",
    );
    check(
        &mut project,
        "migrations/postgres-copy/sample.sql",
        None,
        "mysql",
    );
    check(&mut project, "queries/tsql/sample.sql", None, "tsql");
    check(
        &mut project,
        "queries/tsql/sample.pgsql",
        None,
        "postgresql",
    );
    check(
        &mut project,
        "queries/tsql/override.sql",
        Some("sqlite"),
        "sqlite",
    );
    check(&mut project, "queries/tsql/renamed.sql", None, "tsql");
    check(&mut project, "queries/invalid/sample.sql", None, "mysql");
    let moved = temp.path().join("new-root");
    let file = moved.join("queries/tsql/sample.sql");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    project.root = moved;
    Arc::make_mut(project.document.as_mut().unwrap()).path = Some(file.clone());
    editor.projects(Some(1), vec![project]);
    let view = wait(&editor, |view| {
        view.active_profiles
            .get(&1)
            .is_some_and(|selection| selection.path == file)
    });
    assert_eq!(view.active_profiles[&1].id, "generic");
    assert!(view.active_profiles[&1].directory_warning.is_none());
}

/// Verify authorized prelaunch and diagnostic isolation in the real unified package.
#[test]
#[ignore = "requires the unified SQL ZIP and SQLFluff's language server and CLI on PATH"]
fn unified_sql_reports_diagnostics_for_the_current_dialect() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(project.root.join("README.md")),
        text: "# Fixture".into(),
    }));
    editor.projects(Some(1), vec![project.clone()]);
    save_dialect(&editor, Some("postgresql")).unwrap();
    let postgres = feature_module(&owner, "postgresql");
    let status = |view: &View| {
        view.language_servers
            .get(&1)
            .map(|status| status.document.is_none())
    };
    let before = wait(&editor, |view| view.modules.contains_key(&postgres));
    assert!(status(&before).is_none());
    editor.send(Action::SetProjectExecution(1, true)).unwrap();
    wait(&editor, |view| status(view) == Some(true));
    let file = project.root.join("untouched.sql");
    fs::write(&file, "SELECT 42;\n").unwrap();
    // The same unsaved revision is interpreted under each selected dialect.
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 2,
        revision: 0,
        path: Some(file.clone()),
        text: "SELECT [x] from [dbo].[test];\n".into(),
    }));
    for (id, parse_error) in [("postgresql", true), ("tsql", false), ("postgresql", true)] {
        editor.projects_with_profiles(
            Some(1),
            vec![project.clone()],
            BTreeMap::from([(1, id.into())]),
        );
        let provider = feature_module(&owner, id);
        let view = wait(&editor, |view| {
            view.active_profiles
                .get(&1)
                .is_some_and(|selection| selection.id == id)
                && view
                    .document_diagnostics
                    .get(&(provider.clone(), 2))
                    .is_some_and(|data| data.version == (2, 0))
        });
        assert!(
            view.document_diagnostics
                .keys()
                .all(|(key, _)| key == &provider)
        );
        assert_eq!(
            view.document_diagnostics[&(provider, 2)]
                .diagnostics
                .iter()
                .any(|diag| diag.message.starts_with("PRS:")),
            parse_error,
            "{id}"
        );
    }
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 3,
        revision: 0,
        path: Some(project.root.join("sqlite.sql")),
        text: "SELECT id from account;\n".into(),
    }));
    editor.projects_with_profiles(
        Some(1),
        vec![project.clone()],
        BTreeMap::from([(1, "sqlite".into())]),
    );
    let sqlite = feature_module(&owner, "sqlite");
    let view = wait(&editor, |view| {
        view.document_diagnostics.contains_key(&(sqlite.clone(), 3))
    });
    assert_eq!(view.document_diagnostics.len(), 1);
    assert!(
        !view.document_diagnostics[&(sqlite, 3)]
            .diagnostics
            .iter()
            .any(|diag| diag.message.starts_with("PRS:"))
    );

    let fixture = (
        "postgresql",
        "completion.pgsql",
        "SELECT o.tot¦ FROM (SELECT 8 AS total) AS o;",
    );
    assert_eq!(
        sql_completion(&editor, &owner, &mut project, 4, fixture)[0].label,
        "total"
    );
    wait(&editor, |view| {
        view.language_servers.get(&1).is_some_and(|status| {
            status.name == "sqlfluff-lsp"
                && status.phase == nanobug::plugins::session::LanguageServerPhase::Ready
                && status
                    .document
                    .as_ref()
                    .is_some_and(|(opening, _)| *opening == 4)
        })
    });
    let completion = request(
        &editor,
        &postgres,
        PluginEvent::Complete {
            offset: fixture.2.find('¦').unwrap(),
        },
    )
    .unwrap();
    assert_eq!(completion.output.completion_items[0].label, "total");

    editor.send(Action::SetProjectExecution(1, false)).unwrap();
    wait(&editor, |view| {
        view.language_servers.is_empty() && view.document_diagnostics.is_empty()
    });
    assert_eq!(fs::read_to_string(file).unwrap(), "SELECT 42;\n");
}

/// Recover an existing provider when the new installation cannot open its SQL worker.
#[test]
fn unified_sql_keeps_the_legacy_provider_after_load_failure() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let legacy = install(
        &editor,
        sql_bundle(temp.path(), "postgresql", "pgsql", "ILIKE"),
        "0.2.4",
    );
    let archive = temp.path().join("sql.zip");
    bundle_guest(
        &archive,
        r#"name = "SQL"
id = "sql"
version = "0.1.1"
permissions = ["read_document"]
[engines]
nanobug = "^0.1.0"
[[modules]]
id = "generic"
wasm = "main.wasm"
provides = ["complete"]
document_extensions = ["sql"]
"#,
        "return true;",
        "{}",
        true,
    );
    let unified = install(&editor, archive, "0.1.1");
    let mut project = project(temp.path(), 1);
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(project.root.join("queries.sql")),
        text: "SELECT 1".into(),
    }));
    editor.projects(Some(1), vec![project]);
    let broken = Key {
        namespace: unified,
        instance: Instance {
            project: 1,
            module: "generic".into(),
        },
    };
    let legacy = Key {
        namespace: legacy,
        instance: Instance {
            project: 1,
            module: "language".into(),
        },
    };
    wait(&editor, |view| {
        matches!(view.modules.get(&broken), Some(State::Failed(_)))
    });
    let view = editor.view();
    assert_ne!(view.modules.get(&legacy), Some(&State::Unmatched));
    wait(&editor, |view| {
        view.modules.get(&legacy) == Some(&State::Ready)
    });
    assert!(request(&editor, &legacy, PluginEvent::Complete { offset: 0 }).is_ok());
    assert!(request(&editor, &broken, PluginEvent::Complete { offset: 0 }).is_err());
}

/// Change the active provider in an existing profile and verify the old choice on reopen.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_takes_over_and_disabling_restores_legacy() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let editor = session(&profile, false);
    let namespace = install(
        &editor,
        sql_bundle(temp.path(), "postgresql", "pgsql", "ILIKE"),
        "0.2.4",
    );
    let legacy = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "language".into(),
        },
    };
    let mut project = project(temp.path(), 1);
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(project.root.join("query.sql")),
        text: "ILI".into(),
    }));
    editor.projects(Some(1), vec![project.clone()]);
    wait(&editor, |view| {
        view.modules.get(&legacy) == Some(&State::Ready)
    });
    save_dialect(&editor, Some("postgresql")).unwrap();
    let unified = feature_module(&install_unified(&editor), "postgresql");
    wait(&editor, |view| {
        view.modules.get(&unified) == Some(&State::Ready)
            && view.modules.get(&legacy) == Some(&State::Unmatched)
    });
    assert!(request(&editor, &legacy, PluginEvent::Complete { offset: 3 }).is_err());
    assert_eq!(
        request(&editor, &unified, PluginEvent::Complete { offset: 3 })
            .unwrap()
            .output
            .completion_items[0]
            .label,
        "ILIKE"
    );
    let identity = editor
        .view()
        .installed
        .iter()
        .find(|record| record.release.manifest.id == "sql")
        .unwrap()
        .release
        .manifest
        .identity();
    let scope = ConfigScope::Project(1);
    let mut rejected = nanobug::plugins::session::Config::default();
    rejected
        .plugin_mut(identity)
        .rules
        .insert("postgresql".into(), Rule::Script("return false;".into()));
    editor.send(Action::StageConfig(scope, rejected)).unwrap();
    editor.send(Action::ApplyConfig(scope)).unwrap();
    wait(&editor, |view| {
        view.modules.get(&legacy) == Some(&State::Ready)
            && view.modules.get(&unified) == Some(&State::Unmatched)
    });
    assert!(request(&editor, &unified, PluginEvent::Complete { offset: 3 }).is_err());
    editor
        .send(Action::StageConfig(
            scope,
            nanobug::plugins::session::Config::default(),
        ))
        .unwrap();
    editor.send(Action::ApplyConfig(scope)).unwrap();
    wait(&editor, |view| {
        view.modules.get(&unified) == Some(&State::Ready)
            && view.modules.get(&legacy) == Some(&State::Unmatched)
    });
    editor
        .send(Action::SetEnabled(unified.namespace.clone(), false))
        .unwrap();
    let ready = |editor: &Session| {
        wait(editor, |view| {
            view.modules.get(&legacy) == Some(&State::Ready)
                && view.modules.get(&unified) == Some(&State::Disabled)
        })
    };
    ready(&editor);
    drop(editor);
    let reopened = session(&profile, false);
    reopened.projects(Some(1), vec![project]);
    assert_eq!(ready(&reopened).installed.len(), 2);
    assert_eq!(
        request(&reopened, &legacy, PluginEvent::Complete { offset: 3 })
            .unwrap()
            .output
            .completion_items[0]
            .label,
        "ILIKE"
    );
}

/// The last pre-profile release keeps its wire contract until the new guest takes over.
#[test]
#[ignore = "requires SQL 0.1.1 and the current release ZIP"]
fn unified_sql_profile_upgrade_keeps_the_open_document() {
    use nanobug_plugin_sdk::language::SyntaxKind;

    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let archive = std::env::var_os("NANOBUG_SQL_PRE_PROFILE_ARCHIVE").expect("SQL 0.1.1 ZIP");
    let owner = Key {
        namespace: install(&editor, archive.into(), "0.1.1"),
        instance: Instance {
            project: 1,
            module: "document".into(),
        },
    };
    let mut project = project(temp.path(), 1);
    let source = "SELECT  title FROM account WHERE id = 1;";
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(project.root.join("upgrade.sql")),
        text: source.into(),
    }));
    editor.projects(Some(1), vec![project]);
    wait(&editor, |view| view.active_profiles.contains_key(&1));
    save_dialect(&editor, Some("postgresql")).unwrap();
    let format = feature_module(&owner, "format");
    let check = || {
        let view = wait(&editor, |view| {
            view.installed.len() == 1
                && !view.installed[0].pending_takeover
                && view
                    .active_profiles
                    .get(&1)
                    .is_some_and(|p| p.id == "postgresql")
                && view.modules.get(&format) == Some(&State::Ready)
                && view.modules.get(&feature_module(&owner, "postgresql")) == Some(&State::Ready)
                && view.document_presentations.contains_key(&owner)
        });
        let features = &view.document_presentations[&owner].features;
        assert!(features.highlights.iter().any(|item| {
            item.kind == SyntaxKind::extension("sql.column").unwrap()
                && &source[item.range.start..item.range.end] == "title"
        }));
        let output = request(
            &editor,
            &format,
            PluginEvent::Format {
                selection: None,
                path: None,
            },
        )
        .unwrap()
        .output;
        assert_eq!(output.format_error, None);
        assert_eq!(output.edits.len(), 1);
        assert!(output.edits[0].text.contains('\n'));
        output.edits[0].text.clone()
    };
    let previous = check();
    assert_eq!(install_unified(&editor), owner);
    assert_eq!(check(), previous);
}

/// Check highlighter, outline, folding, offline completion and formatter with one real package.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_archive_presents_and_formats_ordinary_sql() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    let path = project.root.join("test.sql");
    let originally =
        "CREATE TABLE sample (\n    id INT\n);\nSELECT  id,title FROM account WHERE id = 1;";
    fs::write(&path, originally).unwrap();
    for (opening, (path, module, text, prefix, term)) in [
        (path.clone(), "generic", originally, "SEL", "SELECT"),
        (
            project.root.join("query.PSQL"),
            "postgresql",
            originally,
            "ILI",
            "ILIKE",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let opening = opening as u64 + 1;
        project.document = Some(Arc::new(DocumentSnapshot {
            opening,
            revision: 0,
            path: Some(path),
            text: text.into(),
        }));
        editor.projects(Some(1), vec![project.clone()]);
        let complete = feature_module(&owner, module);
        let format = feature_module(&owner, "format");
        let view = wait(&editor, |view| {
            view.modules.get(&complete) == Some(&State::Ready)
                && view.modules.get(&format) == Some(&State::Ready)
                && view
                    .document_presentations
                    .get(&owner)
                    .is_some_and(|value| value.version == (opening, 0))
        });
        let presentation = &view.document_presentations[&owner].features;
        assert_eq!(view.installed.len(), 1);
        assert_eq!(view.active_profiles[&1].id, module);
        assert!(!presentation.highlights.is_empty() && !presentation.folds.is_empty());
        assert!(
            presentation
                .symbols
                .iter()
                .any(|symbol| symbol.name == "sample")
        );
        assert!(
            request(
                &editor,
                &format,
                PluginEvent::Format {
                    selection: None,
                    path: None
                }
            )
            .unwrap()
            .output
            .edits[0]
                .text
                .contains("account")
        );

        let doc = Arc::make_mut(project.document.as_mut().unwrap());
        doc.revision += 1;
        doc.text = prefix.into();
        editor.projects(Some(1), vec![project.clone()]);
        let result = request(
            &editor,
            &complete,
            PluginEvent::Complete {
                offset: prefix.len(),
            },
        )
        .unwrap();
        assert!(
            result
                .output
                .completion_items
                .iter()
                .any(|item| item.label == term)
        );
    }
    let doc = Arc::make_mut(project.document.as_mut().unwrap());
    doc.revision += 1;
    doc.text = "DELIMITER $$\nSELECT 1$$".into();
    editor.projects(Some(1), vec![project]);
    let output = request(
        &editor,
        &feature_module(&owner, "format"),
        PluginEvent::Format {
            selection: None,
            path: None,
        },
    )
    .unwrap()
    .output;
    assert!(output.edits.is_empty() && output.format_error.is_some());
    assert_eq!(fs::read_to_string(path).unwrap(), originally);
}

/// The WASM formatter must handle a large ordinary buffer without tool authorization.
#[test]
#[ignore = "requires the built unified SQL release ZIP"]
fn unified_sql_formats_large_ordinary_buffer_offline() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = install_unified(&editor);
    let mut project = project(temp.path(), 1);
    let source = format!(
        "select '{}' as title;\n{}",
        "x".repeat(70000),
        "select id,name from t;\n".repeat(1250)
    );
    assert!((95000..120 * 1024).contains(&source.len()));
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 11,
        revision: 0,
        path: Some(project.root.join("bulk.sql")),
        text: source.clone(),
    }));
    editor.projects(Some(1), vec![project]);
    let key = feature_module(&owner, "format");
    wait(&editor, |view| {
        view.modules.get(&key) == Some(&State::Ready)
    });
    let output = request(
        &editor,
        &key,
        PluginEvent::Format {
            selection: None,
            path: None,
        },
    )
    .unwrap()
    .output;
    assert_eq!(output.format_error, None);
    assert_eq!(output.edits.len(), 1);
    let formatted = &output.edits[0].text;
    assert!(formatted.contains(&"x".repeat(70000)));
    assert_eq!(formatted.matches("name").count(), 1250);
}

/// Exercise real legacy archives, then hand their live provider over and back.
#[test]
#[ignore = "requires legacy and unified SQL ZIPs plus sqlfluff-lsp and sqlfluff on PATH"]
fn sql_dialect_release_packages_route_presented_features() {
    let archives = legacy_release_archives();
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let mut project = project(temp.path(), 1);
    let install_dialect = |id| {
        let archive = archives.join(format!("nanobug-{id}-plugin.zip"));
        assert!(archive.is_file(), "missing {}", archive.display());
        let namespace = install(&editor, archive, "0.2.4");
        Key {
            namespace,
            instance: Instance {
                project: project.id,
                module: "complete".into(),
            },
        }
    };
    let postgres = install_dialect("postgresql");
    let tsql = install_dialect("tsql");
    let path = project.root.join("fixture.sql");
    let on_disk = "SELECT 42;\n";
    fs::write(&path, on_disk).unwrap();
    let completion = |text: &str| {
        assert_eq!(ex(":complete"), VimAction::PluginComplete);
        PluginEvent::Complete { offset: text.len() }
    };
    for (revision, provider, other, expected, excluded) in [
        (0, &postgres, &tsql, "ILIKE", "TOP"),
        (1, &tsql, &postgres, "TOP", "ILIKE"),
    ] {
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: 1,
            revision,
            path: Some(path.clone()),
            text: String::new(),
        }));
        if revision == 0 {
            editor.projects(Some(1), vec![project.clone()]);
        } else {
            let (buffer_only, name) = dialect_command(":sqldialect! tsql");
            assert!(buffer_only);
            editor.projects_with_profiles(
                Some(1),
                vec![project.clone()],
                BTreeMap::from([(1, name)]),
            );
        }
        wait(&editor, |view| {
            ["document", "complete", "format"]
                .into_iter()
                .all(|module| {
                    view.modules.get(&feature_module(provider, module)) == Some(&State::Ready)
                        && view.modules.get(&feature_module(other, module))
                            == Some(&State::Unmatched)
                })
        });
        let output = request(&editor, provider, completion("")).unwrap().output;
        let contains = |label| {
            output
                .completion_items
                .iter()
                .any(|item| item.label == label)
        };
        assert!(contains(expected));
        assert!(!contains(excluded));
        assert!(request(&editor, other, completion("")).is_err());
    }

    let original = "SELECT  id,title FROM account WHERE id = 1;";
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 2,
        path: Some(path.clone()),
        text: original.into(),
    }));
    editor.projects_with_profiles(
        Some(1),
        vec![project.clone()],
        BTreeMap::from([(1, "tsql".into())]),
    );
    let VimAction::Format(selection) = ex(":format") else {
        panic!("Unexpected formatter command");
    };
    let event = PluginEvent::Format {
        selection: selection.map(|range| [range.start, range.end]),
        path: None,
    };
    assert!(request(&editor, &feature_module(&postgres, "format"), event.clone()).is_err());
    let output = request(&editor, &feature_module(&tsql, "format"), event)
        .unwrap()
        .output;
    assert!(output.format_error.is_none(), "{:?}", output.format_error);
    assert_eq!(output.edits.len(), 1);
    let edit = &output.edits[0];
    assert_eq!((edit.start, edit.end), (0, original.len()));
    assert!(edit.text.contains('\n') && edit.text.contains("account"));

    editor.send(Action::SetProjectExecution(1, true)).unwrap();
    wait(&editor, |view| {
        view.project_execution.get(&1) == Some(&true)
    });
    let sql = "SELECT [x] FROM [dbo].[test];\n";
    for (revision, active, other, override_id, expects_parse_error) in [
        (3, &postgres, &tsql, None, true),
        (4, &tsql, &postgres, Some("tsql"), false),
    ] {
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: 1,
            revision,
            path: Some(path.clone()),
            text: sql.into(),
        }));
        editor.projects_with_profiles(
            Some(1),
            vec![project.clone()],
            override_id
                .into_iter()
                .map(|id| (1, id.to_owned()))
                .collect(),
        );
        let view = wait(&editor, |view| {
            view.document_diagnostics
                .get(&(active.clone(), 1))
                .is_some_and(|diagnostics| diagnostics.version == (1, revision))
        });
        assert!(!view.document_diagnostics.contains_key(&(other.clone(), 1)));
        assert_eq!(
            view.document_diagnostics[&(active.clone(), 1)]
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.starts_with("PRS:")),
            expects_parse_error
        );
    }
    let unified = feature_module(&install_unified(&editor), "tsql");
    let verify_tsql = |active: &Key, standby: &Key| {
        let view = wait(&editor, |view| {
            view.modules.get(active) == Some(&State::Ready)
                && matches!(
                    view.modules.get(standby),
                    Some(State::Unmatched | State::Disabled)
                )
                && view.document_diagnostics.len() == 1
                && view
                    .document_diagnostics
                    .get(&(active.clone(), 1))
                    .is_some_and(|diagnostics| diagnostics.version == (1, 4))
        });
        assert!(
            !view.document_diagnostics[&(active.clone(), 1)]
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.starts_with("PRS:"))
        );
        assert!(request(&editor, standby, completion("")).is_err());
        assert!(
            request(&editor, active, completion(""))
                .unwrap()
                .output
                .completion_items
                .iter()
                .any(|item| item.label == "TOP")
        );
    };
    verify_tsql(&unified, &tsql);
    editor
        .send(Action::SetEnabled(unified.namespace.clone(), false))
        .unwrap();
    verify_tsql(&tsql, &unified);
    assert_eq!(fs::read_to_string(path).unwrap(), on_disk);
}

/// Check project startup, authorization and per-buffer routing with real SQLFluff packages.
#[test]
#[ignore = "requires the language release ZIPs plus sqlfluff-lsp and sqlfluff on PATH"]
fn sql_project_prelaunch_uses_the_authorized_saved_dialect() {
    use nanobug::plugins::session::LanguageServerPhase;

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let editor = session(&profile, false);
    let archives = legacy_release_archives();
    let mut project = project(temp.path(), 1);
    let install_dialect = |id| Key {
        namespace: install(
            &editor,
            archives.join(format!("nanobug-{id}-plugin.zip")),
            "0.2.4",
        ),
        instance: Instance {
            project: project.id,
            module: "complete".into(),
        },
    };
    let postgres = install_dialect("postgresql");
    let tsql = install_dialect("tsql");
    let readme_path = project.root.join("README.md");
    fs::write(&readme_path, "# SQL project\n").unwrap();
    let readme = Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(readme_path),
        text: "# SQL project\n".into(),
    });
    project.document = Some(readme.clone());
    editor.projects(Some(1), vec![project.clone()]);
    editor.send(Action::SetProjectExecution(1, true)).unwrap();
    wait(&editor, |view| {
        view.project_execution.get(&1) == Some(&true)
            && view.modules.get(&postgres) == Some(&State::Unmatched)
            && view.modules.get(&tsql) == Some(&State::Unmatched)
            && !view.language_servers.contains_key(&1)
    });

    editor.send(Action::SetProjectExecution(1, false)).unwrap();
    wait(&editor, |view| {
        view.project_execution.get(&1) == Some(&false)
    });
    let set_dialect = |editor: &Session, dialect| {
        let (reply, response) = async_channel::bounded(1);
        editor
            .send(Action::SetProjectProfile {
                owner: "sql".into(),
                project: 1,
                profile: dialect,
                reply,
            })
            .unwrap();
        response.recv_blocking().unwrap().unwrap();
    };
    set_dialect(&editor, Some("tsql".into()));
    wait(&editor, |view| {
        view.modules.get(&tsql) == Some(&State::Ready)
            && view.modules.get(&postgres) == Some(&State::Unmatched)
            && !view.language_servers.contains_key(&1)
    });

    let prelaunched = |view: &View| {
        view.modules.get(&tsql) == Some(&State::Ready)
            && view.modules.get(&feature_module(&tsql, "document")) == Some(&State::Unmatched)
            && view.modules.get(&feature_module(&tsql, "format")) == Some(&State::Unmatched)
            && view.modules.get(&postgres) == Some(&State::Unmatched)
            && view.language_servers.get(&1).is_some_and(|status| {
                status.document.is_none()
                    && status.name == "sqlfluff-lsp"
                    && status.phase == LanguageServerPhase::Ready
            })
    };
    editor.send(Action::SetProjectExecution(1, true)).unwrap();
    wait(&editor, &prelaunched);
    drop(editor);

    let reopened = session(&profile, false);
    reopened.projects(Some(1), vec![project.clone()]);
    wait(&reopened, &prelaunched);

    let path = project.root.join("fixture.sql");
    fs::write(&path, "SELECT 1;\n").unwrap();
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 2,
        revision: 0,
        path: Some(path.clone()),
        text: "SELECT [x] FROM [dbo].[test];\n".into(),
    }));
    reopened.projects_with_profiles(
        Some(1),
        vec![project.clone()],
        BTreeMap::from([(1, "postgresql".into())]),
    );
    wait(&reopened, |view| {
        view.modules.get(&tsql) == Some(&State::Unmatched)
            && view.language_servers.get(&1).is_some_and(|status| {
                status
                    .document
                    .as_ref()
                    .is_some_and(|(opening, current)| *opening == 2 && current == &path)
                    && status.phase == LanguageServerPhase::Ready
            })
            && view
                .document_diagnostics
                .get(&(postgres.clone(), 2))
                .is_some_and(|diagnostics| {
                    diagnostics.version == (2, 0)
                        && diagnostics
                            .diagnostics
                            .iter()
                            .any(|diagnostic| diagnostic.message.starts_with("PRS:"))
                })
            && !view.document_diagnostics.contains_key(&(tsql.clone(), 2))
    });

    project.document = Some(readme);
    reopened.projects(Some(1), vec![project]);
    wait(&reopened, &prelaunched);
    set_dialect(&reopened, None);
    wait(&reopened, |view| {
        view.modules.get(&tsql) == Some(&State::Unmatched)
            && view.modules.get(&postgres) == Some(&State::Unmatched)
            && !view.language_servers.contains_key(&1)
    });
}

/// Route a provider request through the supervisor and return its version-bound reply.
fn request(
    editor: &Session,
    owner: &Key,
    event: PluginEvent,
) -> Result<nanobug::plugins::session::CallResult, String> {
    let (reply, response) = async_channel::bounded(1);
    editor
        .send(Action::Invoke {
            key: owner.clone(),
            event,
            reply: Some(reply),
            timeout: Duration::from_secs(3),
        })
        .unwrap();
    response.recv_blocking().unwrap()
}

/// Install one package and observe which completion provider follows each SQL file.
#[test]
fn unified_sql_selects_dedicated_suffixes_and_a_generic_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let archive = temp.path().join("sql.zip");
    let mut manifest = String::from(
        "name = 'SQL'\nid = 'sql'\nversion = '0.1.1'\npermissions = ['read_document']\n[engines]\nnanobug = '^0.1.0'\n",
    );
    for id in [
        "generic",
        "postgresql",
        "tsql",
        "oracle-sql",
        "googlesql",
        "db2",
    ] {
        manifest.push_str(&format!(
            "[[modules]]\nid = '{id}'\nwasm = 'main.wasm'\nrule = 'detect.js'\nprovides = ['complete']\ndocument_extensions = ['sql', 'pgsql', 'psql', 'tsql', 'pls', 'plsql', 'pks', 'pkb', 'bqsql', 'db2']\n"
        ));
    }
    bundle_guest(&archive, &manifest, "return true;", "{}", false);
    let namespace = install(&editor, archive, "0.1.1");
    let owner = |module: &str| Key {
        namespace: namespace.clone(),
        instance: Instance {
            project: 1,
            module: module.to_owned(),
        },
    };
    let mut project = project(temp.path(), 1);
    for (opening, (path, expected, other)) in [
        ("one.PGSQL", "postgresql", "generic"),
        ("two.SQL", "generic", "postgresql"),
        ("query.tsql", "tsql", "generic"),
        ("body.pkb", "oracle-sql", "generic"),
        ("report.bqsql", "googlesql", "generic"),
        ("data.db2", "db2", "generic"),
    ]
    .into_iter()
    .enumerate()
    {
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: opening as u64 + 1,
            revision: 0,
            path: Some(project.root.join(path)),
            text: "SELECT 1".into(),
        }));
        editor.projects(Some(1), vec![project.clone()]);
        let expected = owner(expected);
        let other = owner(other);
        let view = wait(&editor, |view| {
            view.modules.get(&expected) == Some(&State::Ready)
                && matches!(
                    view.modules.get(&other),
                    Some(State::Ready | State::Unmatched)
                )
        });
        assert_eq!(view.installed.len(), 1);
        assert_eq!(view.modules.get(&other), Some(&State::Unmatched), "{path}");
        assert!(request(&editor, &expected, PluginEvent::Complete { offset: 0 }).is_ok());
        assert!(request(&editor, &other, PluginEvent::Complete { offset: 0 }).is_err());
    }
}

#[test]
fn sql_dialect_selects_one_provider_across_commands_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let editor = session(&profile, false);
    let postgres = install(
        &editor,
        sql_bundle(temp.path(), "postgresql", "pgsql", "ILIKE"),
        "0.2.4",
    );
    let tsql = install(
        &editor,
        sql_bundle(temp.path(), "tsql", "tsql", "TOP"),
        "0.2.4",
    );
    let mut project = project(temp.path(), 1);
    let sql_file = project.root.join("query.SQL");
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 1,
        revision: 0,
        path: Some(sql_file.clone()),
        text: "select 1".into(),
    }));
    let owner = |namespace: String| Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "language".into(),
        },
    };
    let postgres = owner(postgres);
    let tsql = owner(tsql);
    let verify = |editor: &Session, expected: &Key, other: &Key, keyword: &str, dialect: &str| {
        wait(editor, |view| {
            view.modules.get(expected) == Some(&State::Ready)
                && view.modules.get(other) == Some(&State::Unmatched)
        });
        assert!(
            request(editor, other, PluginEvent::Complete { offset: 0 }).is_err(),
            "inactive dialect completion must be rejected"
        );
        let completion = request(editor, expected, PluginEvent::Complete { offset: 0 }).unwrap();
        assert_eq!(completion.output.completion_items.len(), 1);
        assert_eq!(completion.output.completion_items[0].label, keyword);
        let event = PluginEvent::Format {
            selection: None,
            path: None,
        };
        assert!(request(editor, other, event.clone()).is_err());
        let format = request(editor, expected, event).unwrap();
        assert_eq!(
            format.output.edits[0].text,
            format!("SELECT 1; -- {dialect}")
        );
    };
    editor.projects(Some(1), vec![project.clone()]);
    verify(&editor, &postgres, &tsql, "ILIKE", "postgresql");

    let (buffer_only, dialect) = dialect_command(":sqldialect tsql");
    assert!(!buffer_only);
    let (reply, result) = async_channel::bounded(1);
    editor
        .send(Action::SetProjectProfile {
            owner: "sql".into(),
            project: 1,
            profile: Some(dialect),
            reply,
        })
        .unwrap();
    assert!(result.recv_blocking().unwrap().is_ok());
    verify(&editor, &tsql, &postgres, "TOP", "tsql");

    let (buffer_only, dialect) = dialect_command(":sqldialect! POSTGRESQL");
    assert!(buffer_only);
    editor.projects_with_profiles(
        Some(1),
        vec![project.clone()],
        BTreeMap::from([(1, dialect)]),
    );
    verify(&editor, &postgres, &tsql, "ILIKE", "postgresql");

    let original = project.document.as_ref().unwrap().as_ref().clone();
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 2,
        path: Some(project.root.join("query.pgsql")),
        ..original.clone()
    }));
    editor.projects(Some(1), vec![project.clone()]);
    verify(&editor, &postgres, &tsql, "ILIKE", "postgresql");
    drop(editor);

    let reopened = session(&profile, false);
    project.document = Some(Arc::new(DocumentSnapshot {
        opening: 3,
        ..original
    }));
    reopened.projects(Some(1), vec![project]);
    verify(&reopened, &tsql, &postgres, "TOP", "tsql");
}
