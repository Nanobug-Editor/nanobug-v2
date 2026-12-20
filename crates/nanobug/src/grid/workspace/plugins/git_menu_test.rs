//! Real installed Git ZIP: pointer/caret menus and clipboard through native input and Session.
use super::*;

/// The installed guest requests a comparison; native typing, undo and save use the host document.
pub(super) async fn verify_shared_local_comparison(app:&gpui::AsyncApp,window:gpui::WindowHandle<Workspace>,project:&std::path::Path)->Result<()> {
    step(app,window,|workspace,native,cx|{
        for token in ["space","g","g"] {native_key(workspace,token,native,cx)?;}Ok(())
    })?;
    until(app,window,"reopen before local comparison",|workspace|Ok(workspace.plugins.surface.native().is_some())).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"2",native,cx))?;
    until(app,window,"local comparison source",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.focus()=="local"))).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"m",native,cx))?;
    until(app,window,"local comparison menu",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().context_menu.is_some()))).await?;
    step(app,window,|workspace,native,cx|{
        let menu=workspace.plugins.surface.native().unwrap().frame().context_menu.as_ref().unwrap();
        let moves=menu.tree.levels["root"].items.iter().filter(|entry|entry.enabled && !matches!(entry.kind,nanobug_plugin_sdk::panel::MenuKind::Separator))
            .position(|entry|entry.id=="root:work-diff").context("enabled local comparison")?;
        native_key(workspace,"home",native,cx)?;
        for _ in 0..moves {native_key(workspace,"j",native,cx)?;}
        native_key(workspace,"enter",native,cx)
    })?;
    until(app,window,"shared editable comparison bound",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().panes.iter().any(|pane|pane.id=="new" && matches!(&pane.content,Content::Text{document} if document.binding.is_some() && !document.read_only))))).await?;
    let before=fs::read_to_string(project.join("src/nested/first.rs"))?;
    step(app,window,|workspace,native,cx|native_key(workspace,"enter",native,cx))?;
    until(app,window,"editable comparison focused",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.focus()=="new"))).await?;
    step(app,window,|workspace,native,cx|{
        native_key(workspace,"home",native,cx)?;native_key(workspace,"i",native,cx)?;
        ensure!(workspace.plugins.surface.native().unwrap().accepts_text(),"bound local comparison accepts insert mode");
        workspace.replace_text_in_range(None,"// shared comparison edit\n",native,cx);
        ensure!(workspace.plugins.surface.native().unwrap().editor().unwrap().vim().doc.text.contains("shared comparison edit"),"native comparison received typed text");
        native_key(workspace,"escape",native,cx)
    })?;
    until(app,window,"shared editor sees comparison edit",|workspace|Ok(workspace.projects.active().editor.vim().doc.text.contains("shared comparison edit"))).await?;
    ensure!(fs::read_to_string(project.join("src/nested/first.rs"))?==before,"typing remains unsaved");
    step(app,window,|workspace,native,cx|native_key(workspace,"u",native,cx))?;
    until(app,window,"shared undo restores editor",|workspace|Ok(!workspace.projects.active().editor.vim().doc.text.contains("shared comparison edit"))).await?;
    step(app,window,|workspace,native,cx|{
        native_key(workspace,"i",native,cx)?;
        workspace.replace_text_in_range(None,"// saved comparison edit\n",native,cx);
        native_key(workspace,"escape",native,cx)?;native_key(workspace,"ctrl-s",native,cx)
    })?;
    until(app,window,"comparison save reaches disk",|_|Ok(fs::read_to_string(project.join("src/nested/first.rs"))?.contains("saved comparison edit"))).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"q",native,cx))?;
    until(app,window,"local comparison hidden",|workspace|Ok(workspace.plugins.surface.native().is_none())).await?;
    step(app,window,|workspace,native,cx|{
        for token in ["space","g","g"] {native_key(workspace,token,native,cx)?;}Ok(())
    })?;
    until(app,window,"local comparison restored",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().panes.iter().any(|pane|pane.id=="local-files")))).await?;
    Ok(())
}

/// Checkout must save real dirty buffers before switching, and hiding never cancels a write.
pub(super) async fn verify_checkout_save_barrier(app:&gpui::AsyncApp,window:gpui::WindowHandle<Workspace>,project:&std::path::Path)->Result<()> {
    fixture_git(project,&["branch","topic"])?;
    step(app,window,|workspace,native,cx|native_key(workspace,"q",native,cx))?;
    until(app,window,"panel hidden before editing",|workspace|Ok(workspace.plugins.surface.native().is_none())).await?;
    let expected=step(app,window,|workspace,native,cx|{
        workspace.open(project.join("src/nested/first.rs"),native,cx);
        native_key(workspace,"i",native,cx)?;
        workspace.replace_text_in_range(None,"// host save barrier\n",native,cx);
        native_key(workspace,"escape",native,cx)?;
        ensure!(workspace.projects.active().editor.modified(),"fixture must contain a real unsaved editor change");
        let expected=workspace.projects.active().editor.vim().doc.text.clone();
        for token in ["space","g","g"] {native_key(workspace,token,native,cx)?;}
        Ok(expected)
    })?;
    until(app,window,"panel reopened for checkout",|workspace|Ok(workspace.plugins.surface.native().is_some())).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"r",native,cx))?;
    until(app,window,"new local topic",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().panes.iter().any(|pane|pane.id=="local" && matches!(&pane.content,Content::List{rows,..}
            if rows.iter().any(|row|row.id=="refs/heads/topic")))))).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"2",native,cx))?;
    until(app,window,"checkout local focus",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.focus()=="local"))).await?;
    step(app,window,|workspace,native,cx|{
        for token in ["home","j","m"] {native_key(workspace,token,native,cx)?;}Ok(())
    })?;
    until(app,window,"fixed topic checkout menu",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().context_menu.as_ref().is_some_and(|menu|menu.target["reference"]["name"]=="refs/heads/topic")))).await?;
    step(app,window,|workspace,native,cx|native_key(workspace,"enter",native,cx))?;
    until(app,window,"topic checked out after save",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().panes.iter().any(|pane|pane.id=="local" && matches!(&pane.content,Content::List{rows,..}
            if rows.iter().any(|row|row.id=="refs/heads/topic" && row.current)))))).await?;
    ensure!(fs::read_to_string(project.join("src/nested/first.rs"))?==expected,"checkout must first save host text");
    step(app,window,|workspace,native,cx|{
        ensure!(!workspace.projects.active().editor.modified(),"saved editor is clean");
        for token in ["home","m"] {native_key(workspace,token,native,cx)?;}Ok(())
    })?;
    until(app,window,"main checkout menu",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().context_menu.as_ref().is_some_and(|menu|menu.target["reference"]["name"]=="refs/heads/main")))).await?;
    step(app,window,|workspace,native,cx|{
        native_key(workspace,"enter",native,cx)?;
        native_key(workspace,"q",native,cx)
    })?;
    until(app,window,"hidden checkout finishes",|workspace|Ok(workspace.plugins.surface.native().is_none()
        && workspace.plugins.view.repository_tools.is_empty()
        && workspace.plugins.view.runtime_status.values().all(|state|state.pending==0))).await?;
    let output=Command::new("git").args(["symbolic-ref","--short","HEAD"]).current_dir(project).output()?;
    ensure!(output.status.success() && String::from_utf8(output.stdout)?.trim()=="main","q must not cancel accepted checkout");
    Ok(())
}

pub(super) async fn verify_context_menus(
    app: &gpui::AsyncApp, window: gpui::WindowHandle<Workspace>, project: &std::path::Path,
) -> Result<()> {
    step(app, window, |workspace, native, cx| native_key(workspace,"2",native,cx))?;
    until(app,window,"local focus before menu",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.focus()=="local"))).await?;
    step(app,window,|workspace,native,cx| native_key(workspace,"m",native,cx))?;
    until(app,window,"current branch menu from m",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.frame().context_menu.as_ref().is_some_and(|menu| menu.target["class"]=="current")))).await?;
    step(app,window,|workspace,native,cx| {
        let menu=workspace.plugins.surface.native().unwrap().frame().context_menu.as_ref().unwrap();
        ensure!(matches!(menu.anchor,nanobug_plugin_sdk::panel::MenuAnchor::Selection{..}),"m anchors to row");
        native_key(workspace,"escape",native,cx)
    })?;
    until(app,window,"menu dismissed",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.frame().context_menu.is_none()))).await?;
    observe_native_hit_frame(app,window).await?;
    step(app,window,|workspace,native,cx| {
        let panel=workspace.plugins.surface.native().unwrap();
        let pane=panel.frame().panes.iter().find(|pane| pane.id=="remote").context("remote")?;
        let Content::List{rows,..}=&pane.content else { anyhow::bail!("remote list"); };
        let index=rows.iter().position(|row| row.id=="refs/remotes/origin/main").context("remote main row")?;
        let area=panel.pane_area("remote").context("remote geometry")?;
        let position=workspace.metrics.at(area.x as f32+6.5,area.y as f32+1.5+index as f32);
        workspace.right_mouse_down(&MouseDownEvent{button:MouseButton::Right,position,click_count:1,..Default::default()},native,cx);
        Ok(())
    })?;
    until(app,window,"remote pointer menu",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.frame().context_menu.as_ref().is_some_and(|menu|
            menu.target["class"]=="remote" && menu.target["reference"]["name"]=="refs/remotes/origin/main")))).await?;
    step(app,window,|workspace,native,cx| {
        ensure!(matches!(workspace.plugins.surface.native().unwrap().frame().context_menu.as_ref().unwrap().anchor,
            nanobug_plugin_sdk::panel::MenuAnchor::Pointer{..}),"right click anchors to pointer");
        native_key(workspace,"escape",native,cx)
    })?;
    until(app,window,"remote menu dismissed",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.frame().context_menu.is_none()))).await?;
    step(app,window,|workspace,native,cx| native_key(workspace,"2",native,cx))?;
    until(app,window,"local ready for history",|workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.focus()=="local"))).await?;
    step(app,window,|workspace,native,cx| native_key(workspace,"enter",native,cx))?;
    until(app,window,"history menu target",|workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.focus()=="history" && panel.frame().panes.iter().any(|pane| pane.id=="history"
            && matches!(&pane.content,Content::List{rows,..} if !rows.is_empty()))))).await?;
    step(app,window,|workspace,native,cx| native_key(workspace,"m",native,cx))?;
    until(app,window,"commit menu visible",|workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().context_menu.as_ref().is_some_and(|menu| menu.target["class"]=="commit")))).await?;
    let output=Command::new("git").args(["rev-parse","HEAD"]).current_dir(project).output()?;
    ensure!(output.status.success(), "read fixture HEAD");
    let expected=String::from_utf8(output.stdout)?.trim().to_owned();
    step(app,window,|workspace,native,cx| {
        let target=workspace.plugins.surface.native().unwrap().frame().context_menu.as_ref().unwrap().target.clone();
        ensure!(target["commits"][0]==expected,"single menu points at current first history row: {target:?}");
        native_key(workspace,"home",native,cx)?;
        native_key(workspace,"enter",native,cx)?;
        Ok(())
    })?;
    wait_for_clipboard(app,window,&expected).await?;
    until(app,window,"copy closes menu and restores history",|workspace| Ok(workspace.plugins.surface.native()
        .is_some_and(|panel| panel.frame().context_menu.is_none() && panel.focus()=="history"))).await?;
    step(app,window,|workspace,native,cx| {
        for token in ["V","j","m"] {native_key(workspace,token,native,cx)?;}
        Ok(())
    })?;
    until(app,window,"multi commit menu",|workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().context_menu.as_ref().is_some_and(|menu|menu.target["commits"].as_array().is_some_and(|ids|ids.len()==2))))).await?;
    let output=Command::new("git").args(["log","-2","--format=%H"]).current_dir(project).output()?;
    ensure!(output.status.success(),"fixture OIDs");
    let expected=String::from_utf8(output.stdout)?.trim().to_owned();
    step(app,window,|workspace,native,cx| {
        let menu=workspace.plugins.surface.native().unwrap().frame().context_menu.as_ref().unwrap();
        ensure!(!menu.tree.levels["root"].items.iter().find(|entry|entry.id=="root:checkout").unwrap().enabled,
            "single target action cannot silently take the first member");
        native_key(workspace,"home",native,cx)?;
        native_key(workspace,"enter",native,cx)?;
        Ok(())
    })?;
    wait_for_clipboard(app,window,&expected).await?;
    until(app,window,"multi copy menu dismissed",|workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().context_menu.is_none()))).await?;
    step(app,window,|workspace,native,cx| {
        native_key(workspace,"escape",native,cx)?;
        ensure!(workspace.plugins.surface.native().unwrap().focus()=="history","Escape clears selection before returning");
        native_key(workspace,"home",native,cx)
    })?;
    Ok(())
}

/// Menu actions cross the asynchronous guest boundary before publishing the native clipboard.
/// Observe that result after returning to the event loop; reading in the key event races it.
async fn wait_for_clipboard(app:&gpui::AsyncApp,window:gpui::WindowHandle<Workspace>,expected:&str)->Result<()> {
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
    loop {
        let copied=step(app,window,|_,_,cx|Ok(cx.read_from_clipboard().and_then(|item|item.text())))?;
        if copied.as_deref()==Some(expected) {return Ok(());}
        ensure!(std::time::Instant::now()<deadline,"menu clipboard result: {copied:?}, expected {expected:?}");
        app.background_executor().timer(std::time::Duration::from_millis(10)).await;
    }
}
