//! Save only the owning project's repository documents before its explicit native tool.
use nanobug::filesystem::display_path;
use super::*;
use anyhow::Context as _;
use std::path::Path;
use crate::grid::workspace::projects::WorkspaceTabs;

/// Capture all dirty buffer versions before saving, deduplicating shared editor views.
fn save_documents(projects:&mut WorkspaceTabs,scope:u64,root:&Path)->anyhow::Result<()> {
    let tab=projects.indexed().find(|(_,project)|project.plugin_scope==scope)
        .map(|(tab,_)|tab).context("原项目已关闭，操作已取消")?;
    // A comparison may be the only view that has materialized the newest shared edit.
    projects.project_mut(tab).refresh_shared_documents();
    let project=projects.project(tab);
    let root=std::fs::canonicalize(root)?;
    let mut seen=std::collections::BTreeSet::new();
    let mut pending=Vec::new();
    let mut capture=|doc:&nanobug::document::Document|->anyhow::Result<()> {
        if !doc.modified() || !seen.insert(doc.buffer_number()) {return Ok(());}
        let path=doc.path.as_ref().context("仓库中有未命名文档，请先指定保存路径")?;
        let resolved=if path.exists(){std::fs::canonicalize(path)?}else{
            std::fs::canonicalize(path.parent().context("文件没有父目录")?)?.join(path.file_name().context("文件没有名称")?)
        };
        if resolved.starts_with(&root) {pending.push((doc.buffer_number(),doc.revision,path.clone()));}
        Ok(())
    };
    for (_,editor) in project.editors() {for buffer in editor.buffers(){capture(&buffer.vim.doc)?;}}
    for doc in project.detached_documents() {capture(doc)?;}
    for (number,revision,path) in pending {
        let project=projects.project(tab);
        anyhow::ensure!(project.plugin_scope==scope,"项目已变化，操作已取消");
        let visible=project.editors().find_map(|(pane,editor)|editor.buffers().iter().enumerate()
            .find(|(_,buffer)|buffer.vim.doc.buffer_number()==number).map(|(index,buffer)|(pane,index,buffer.vim.doc.revision)));
        if let Some((pane,index,current))=visible {
            anyhow::ensure!(current==revision,"文档在保存期间已变化：{}",display_path(&path));
            projects.save_editor_buffer(tab,pane,index,None)?;
        } else {
            let doc=project.detached_documents().find(|doc|doc.buffer_number()==number).context("文档已关闭")?;
            anyhow::ensure!(doc.revision==revision,"文档在保存期间已变化：{}",display_path(&path));
            projects.save_detached_buffer(tab,number,None)?;
        }
    }
    Ok(())
}

impl Workspace {
    /// Deliver native UI requests once, leaving the source project's retained panel intact.
    pub(super) fn process_plugin_workspace_requests(&mut self,previous:&nanobug::plugins::session::View,window:&mut gpui::Window,cx:&mut gpui::Context<Self>){
        let requests:Vec<_>=self.plugins.view.workspace_requests.iter().filter(|(id,_)|!previous.workspace_requests.contains_key(id)).map(|(id,r)|(*id,r.clone())).collect();
        for (id,request) in requests{
            if !self.projects.indexed().any(|(_,project)|project.plugin_scope==request.project){if let Some(session)=&self.plugins.session{let _=session.send(Action::WorkspaceResult(id,Err("原项目已关闭".into())));}continue;}
            match request.request{
                nanobug_plugin_sdk::WorkspaceRequest::ChooseDirectory{initial}=>{
                    let opened=self.choose_directory(initial.map(std::path::PathBuf::from),move|workspace,path,_,_|{if let Some(session)=&workspace.plugins.session{let _=session.send(Action::WorkspaceResult(id,Ok(serde_json::json!({"path":path}))));}},window,cx);
                    if !opened && let Some(session) = &self.plugins.session {
                        let _ = session.send(Action::WorkspaceResult(
                            id,
                            Err("文件浏览器正在使用中".into()),
                        ));
                    }
                },
                nanobug_plugin_sdk::WorkspaceRequest::OpenProject{path}=>{
                    let result=std::fs::canonicalize(&path).map_err(|e|e.to_string()).and_then(|root|{if !root.is_dir(){return Err("项目路径不是目录".into());}self.open_project_path(root,None,window,cx);Ok(serde_json::json!({"path":path}))});
                    self.sync_plugin_projects();if let Some(session)=&self.plugins.session{let _=session.send(Action::WorkspaceResult(id,result));}
                }
            }
        }
    }
    /// Consume each new request once even when unrelated Session views arrive before its ack.
    pub(super) fn prepare_repository_tools(&mut self,previous:&nanobug::plugins::session::View) {
        let pending:Vec<_>=self.plugins.view.repository_tools.iter().filter(|(id,_)|!previous.repository_tools.contains_key(id))
            .map(|(id,request)|(*id,request.clone())).collect();
        for (id,request) in pending {
            let result=save_documents(&mut self.projects,request.project,&request.root).map_err(|error|format!("{error:#}"));
            self.sync_plugin_projects();
            if let Some(session)=&self.plugins.session {let _=session.send(Action::RepositorySaved(id,result));}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_barrier_materializes_unrendered_comparison_edits() {
        let directory=tempfile::tempdir().unwrap();
        let path=directory.path().join("file.txt");
        std::fs::write(&path,"before\n").unwrap();
        let mut projects=WorkspaceTabs::new(vec![directory.path().to_path_buf()]);
        let mut comparison=projects.project_mut(0).comparison_document(&path).unwrap();
        comparison.replace(0..6,"after",true);
        let scope=projects.project(0).plugin_scope;
        save_documents(&mut projects,scope,directory.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(),"after\n");
    }
    #[test]
    fn save_barrier_saves_only_owning_repository_and_rejects_disk_conflict() {
        let directory=tempfile::tempdir().unwrap();
        let roots:Vec<_>=["one","two"].iter().map(|name|{
            let root=directory.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("file.txt"),"original\n").unwrap();root
        }).collect();
        let mut projects=WorkspaceTabs::new(roots.clone());
        for (index,root) in roots.iter().enumerate() {
            let project=projects.project_mut(index);
            project.editor.open(root.join("file.txt"),0.).unwrap();
            project.editor.edit(|vim,register|{vim.text("i!",register);vim.key("Escape",register)});
        }
        let scope=projects.project(0).plugin_scope;
        save_documents(&mut projects,scope,&roots[0]).unwrap();
        assert_eq!(std::fs::read_to_string(roots[0].join("file.txt")).unwrap(),"!original\n");
        assert_eq!(std::fs::read_to_string(roots[1].join("file.txt")).unwrap(),"original\n");
        assert!(projects.project(1).editor.modified());
        projects.project_mut(0).editor.edit(|vim,register|{vim.text("i?",register);vim.key("Escape",register)});
        std::fs::write(roots[0].join("file.txt"),"external replacement\n").unwrap();
        assert!(save_documents(&mut projects,scope,&roots[0]).is_err());
        assert_eq!(std::fs::read_to_string(roots[0].join("file.txt")).unwrap(),"external replacement\n");
        assert!(projects.project(0).editor.modified());
    }
}
