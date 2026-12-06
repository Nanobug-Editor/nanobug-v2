//! Shared text is attached only by the workspace after checking an opaque host grant.
use super::*;

impl NativePanel {
    pub(in crate::grid) fn bound_document(&self,pane:&str,handle:u64)->bool{
        self.panes.get(pane).is_some_and(|state|state.bound_handle==Some(handle))
    }
    pub(in crate::grid) fn refresh_bound_document(&mut self,pane:&str){
        let changed=self.panes.get_mut(pane).and_then(|state|state.editor.as_mut()).is_some_and(|editor|{
            let revision=editor.vim().doc.revision;editor.refresh_shared_documents();revision!=editor.vim().doc.revision
        });
        if changed && let Some(Content::Text{document})=self.frame.panes.iter().find(|entry|entry.id==pane).map(|entry|&entry.content)
            && let Some(group)=document.presentation.scroll_group.clone(){self.realign_comparison_group(&group);}
    }
    pub(in crate::grid) fn document_bindings(&self)->Vec<(String,u64)>{
        self.frame.panes.iter().filter_map(|pane|match &pane.content {
            Content::Text{document}=>document.binding.map(|handle|(pane.id.clone(),handle)),_=>None
        }).collect()
    }

    /// A guest-provided text revision never replaces this shared document's text or undo tree.
    pub(in crate::grid) fn bind_document(&mut self,pane:&str,handle:u64,doc:Option<Document>){
        let read_only=self.frame.panes.iter().find(|entry|entry.id==pane).is_none_or(|pane|!matches!(&pane.content,Content::Text{document} if !document.read_only));
        let Some(state)=self.panes.get_mut(pane)else{return};
        let mut changed=false;
        match doc {
            Some(doc)=>{
                if state.bound_handle!=Some(handle){
                    let position=state.editor.as_ref().map(|editor|(editor.vim().doc.location(editor.vim().doc.cursor),editor.buffer().scroll.y().target(),editor.buffer().scroll.x().target()));
                    state.editor=Some(if read_only {EditorWindow::read_only(doc)}else{EditorWindow::new(doc)});state.bound_handle=Some(handle);changed=true;
                    if let (Some(editor),Some((caret,top,left)))=(&mut state.editor,position){editor.restore_native_view(caret,top,left,0);}
                }else if let Some(editor)=state.editor.as_mut(){
                    let revision=editor.vim().doc.revision;editor.refresh_shared_documents();changed=editor.vim().doc.revision!=revision;
                }
            }
            None=>{
                if state.bound_handle.take().is_some(){state.editor=Some(EditorWindow::read_only(Document::new("")));}
                self.error=Some("共享文档授权已失效，请重新打开比较。".into());
            }
        }
        if changed {
            if let Some(Content::Text{document})=self.frame.panes.iter().find(|entry|entry.id==pane).map(|entry|&entry.content){
                if let Some(group)=document.presentation.scroll_group.clone(){self.realign_comparison_group(&group);}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_comparison_joins_text_undo_save_and_rejects_guest_replacement(){
        let directory=tempfile::tempdir().unwrap();let path=directory.path().join("shared.rs");
        std::fs::write(&path,"fn original() {}\n").unwrap();
        let mut peer=Document::open(&path).unwrap();
        let frame:Panel=serde_json::from_value(json!({"id":"test","focus":"local","layout":{"type":"pane","id":"local"},"panes":[{"id":"local","title":"Local","content":{"type":"text","document":{"id":"shared","binding":7}}}]})).unwrap();
        frame.validate().unwrap();let mut native=NativePanel::new(&frame,1,"");
        native.layout(Rect{w:80,h:20,..Default::default()});
        native.bind_document("local",7,Some(peer.shared_view()));
        let spacing=TextSpacing::new(std::sync::Arc::new(gpui::NoopTextSystem::new()),gpui::FontId(0),16.,9.);
        native.key(&Keystroke::parse("i").unwrap(),&spacing,directory.path(),0.);
        native.text("// 中文\n");
        native.key(&Keystroke::parse("escape").unwrap(),&spacing,directory.path(),0.);
        peer.refresh_shared();assert!(peer.text.starts_with("// 中文\n"));assert!(peer.modified());
        native.key(&Keystroke::parse("u").unwrap(),&spacing,directory.path(),0.);
        peer.refresh_shared();assert_eq!(peer.text,"fn original() {}\n");
        peer.replace(0..0,"// external view\n",true);
        native.refresh_bound_document("local");assert_eq!(native.editor().unwrap().vim().doc.text,peer.text);
        native.key(&Keystroke::parse("ctrl-s").unwrap(),&spacing,directory.path(),0.);
        assert_eq!(std::fs::read_to_string(path).unwrap(),peer.text);
        let mut invalid=frame.clone();if let Content::Text{document}=&mut invalid.panes[0].content{document.text="guest overwrite".into();}
        assert!(invalid.validate().is_err());
        native.bind_document("local",7,None);
        native.key(&Keystroke::parse("i").unwrap(),&spacing,directory.path(),0.);
        assert!(!native.accepts_text());
    }
}
