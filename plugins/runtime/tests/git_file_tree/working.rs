//! Exercise persisted working-file navigation with the real guest and normal interactive budget.

use super::*;

/// A populated working tree must remain navigable after loading a newly added file's full diff.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_working_diff_returns_and_opens_another_file() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("built Git ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    extract_guest(Path::new(&archive), &wasm)?;
    let mut worker = Worker::start()?;
    let mut initial = input(PluginEvent::Command {
        id: "open".into(),
        argument: json!(null),
    });
    initial.ui_state_enabled = true;
    let opened = worker.result(
        1,
        Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(),
            wasm,
            interactive: true,
            input: Box::new(initial),
        },
    )?;
    let call = |worker: &mut Worker, id, event| {
        let mut input = input(event);
        input.ui_state_enabled = true;
        worker.result(
            id,
            Request::Call {
                id,
                instance: instance(),
                input: Box::new(input),
                interactive: true,
            },
        )
    };
    let response = |token, reply| PluginEvent::ServiceResult {
        result: ServiceResult {
            token,
            value: Ok(json!({
                "code":0, "truncated":false, "stderr":"",
                "stdout":json!({"result":{"Ok":reply}}).to_string(),
            })),
        },
    };
    let event = |action: &str, argument| PluginEvent::Ui {
        action: action.into(),
        argument,
    };
    let file_count = 2602;
    let paths: Vec<_> = (0..file_count)
        .map(|index| {
            format!(
                ".codex/work/before-{}/src/grid/windows/module-{index:03}.rs",
                index % 12,
            )
        })
        .collect();
    let files: Vec<_> = paths
        .iter()
        .map(|path| {
            json!({
                "path":path, "status":"A", "source":{"kind":"unstaged"}, "version":"a".repeat(64),
            })
        })
        .collect();
    let snapshot = json!({
        "root":"C:/fixture", "head":"a".repeat(40), "branch":"main", "references":[],
        "files":files, "remotes":[], "upstream":null, "merge":null,
    });
    call(
        &mut worker,
        2,
        response(
            opened.services[0].token,
            json!({"kind":"snapshot","snapshot":snapshot}),
        ),
    )?;
    let work = call(
        &mut worker,
        3,
        event("section", json!({"section":"commit"})),
    )?;
    ensure!(panel(&work)?.focus.as_deref() == Some("work-files"));
    let text = (0..250)
        .map(|line| format!("pub fn line_{line}() {{ let value = {line}; }}\n"))
        .collect::<String>();
    for (round, path) in paths.iter().take(2).enumerate() {
        let id = 10 + round as u64 * 10;
        let opened = call(
            &mut worker,
            id,
            event(
                "open-working-file",
                json!({"pane":"work-files","id":format!("unstaged:{path}")}),
            ),
        )?;
        ensure!(
            panel(&opened)?.focus.as_deref() == Some("new"),
            "file {round}: Enter did not focus diff"
        );
        let token = if round == 0 {
            work.services
                .first()
                .context("automatic first-file preview")?
                .token
        } else {
            opened
                .services
                .first()
                .context("request next working-file diff")?
                .token
        };
        let rows: Vec<_> = (0..250)
            .map(|line| json!([line, null, "addition", null]))
            .collect();
        let diff = json!({
            "path":path, "source":{"kind":"unstaged"}, "version":"a".repeat(64),
            "new":{"exists":true,"mode":"100644","text":text},
            "old":{"exists":false,"mode":"100644","text":""}, "rows":rows,"changes":[],
        });
        let reply = if round == 0 {
            json!({"kind":"work_preview","snapshot":snapshot,"diff":diff,"diff_error":null,"message":""})
        } else {
            json!({"kind":"diff","diff":diff})
        };
        let preview = call(&mut worker, id + 1, response(token, reply))?;
        ensure!(
            panel(&preview)?.panes.iter().any(|pane| pane.id == "new"
                && matches!(&pane.content, Content::Text { document } if document.text == text)),
            "file {round}: complete working-file content did not arrive; notice={:?}; focus={:?}",
            panel(&preview)?.notice,
            panel(&preview)?.focus
        );
        let started = std::time::Instant::now();
        let escaped = call(
            &mut worker,
            id + 2,
            event("escape", json!({"pane":"new","focus":"new"})),
        )?;
        ensure!(
            panel(&escaped)?.focus.as_deref() == Some("work-files"),
            "file {round}: Escape did not return to pending changes"
        );
        eprintln!(
            "{file_count} working files: Escape after diff {round} in {:?}",
            started.elapsed()
        );
    }
    Ok(())
}
