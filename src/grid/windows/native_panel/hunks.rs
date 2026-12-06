//! Version-bound hunk arrows; all replacements edit the host document once, never its disk or index.
use super::*;

#[derive(Clone)]
pub(super) struct Group {
    pub columns:[String;2],pub versions:[(u64,u64);2],pub changes:Vec<nanobug_comparison::Change>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::{comparison::{ComparisonPane,two_way},panel::TextDocument};

    fn panel(local:&str,source:&str)->(NativePanel,Document){
        let document=Document::new(local);
        let diff=nanobug_comparison::compare(source,local);
        let view=two_way(
            ComparisonPane::new("local","Local",TextDocument{id:"shared".into(),binding:Some(7),..Default::default()}),
            ComparisonPane::new("source","Snapshot",TextDocument{id:"snapshot".into(),text:source.into(),read_only:true,..Default::default()}),
            &diff.rows,"diff");
        let frame=Panel{id:"test".into(),focus:Some("local".into()),layout:view.layout,panes:view.panes,..Default::default()};
        frame.validate().unwrap();
        let mut panel=NativePanel::new(&frame,1,"");panel.layout(Rect{w:100,h:25,..Default::default()});
        panel.bind_document("local",7,Some(document.shared_view()));panel.finish_comparisons();(panel,document)
    }

    #[test]
    fn arrows_apply_one_shared_undo_for_insert_delete_unicode_and_eof(){
        let spacing=TextSpacing::new(std::sync::Arc::new(gpui::NoopTextSystem::new()),gpui::FontId(0),16.,9.);
        for (local,source) in [("a\nold\nz","a\n\t中文\nz"),("a\nz","a\nb\nz"),("a\nb\nz","a\nz"),("","中"),("中",""),("same\n","same"),("same","same\n")] {
            let (mut panel,mut peer)=panel(local,source);
            let versions=panel.hunks["diff"].versions;
            assert_eq!(panel.hunks["diff"].changes.len(),1,"{local:?} -> {source:?}");
            let x=panel.pane_area("local").unwrap().w;
            let y=panel.content_area("source").unwrap().y;
            panel.hunk_hits.push(Hit{x,y,group:"diff".into(),index:0,versions,geometry:panel.hit_geometry()});
            assert!(panel.hunk_press(x,y));peer.refresh_shared();assert_eq!(peer.text,source);
            panel.key(&Keystroke::parse("u").unwrap(),&spacing,Path::new("."),0.);
            peer.refresh_shared();assert_eq!(peer.text,local,"one undo restores complete original");
        }
    }

    #[test]
    fn locked_target_rejects_replace_and_append_until_unlocked() {
        let (mut panel,mut peer)=panel("local\n","source\n");
        let versions=panel.hunks["diff"].versions;
        panel.locked_panes.insert("local".into());
        assert!(!panel.apply_hunk_variant("diff",0,versions,false));
        assert!(!panel.apply_hunk_variant("diff",0,versions,true));
        peer.refresh_shared();assert_eq!(peer.text,"local\n");
        panel.locked_panes.clear();
        assert!(panel.apply_hunk_variant("diff",0,versions,false));
        peer.refresh_shared();assert_eq!(peer.text,"source\n");
    }

    #[test]
    fn old_arrow_cannot_apply_after_another_view_changes_document(){
        let (mut panel,mut peer)=panel("local\n","source\n");let versions=panel.hunks["diff"].versions;
        peer.replace(0..0,"new first line\n",true);
        assert!(!panel.apply_hunk("diff",0,versions));peer.refresh_shared();assert_eq!(peer.text,"new first line\nlocal\n");
        panel.realign_comparison_group("diff");panel.finish_comparisons();let versions=panel.hunks["diff"].versions;
        assert!(panel.apply_hunk("diff",0,versions));peer.refresh_shared();assert_eq!(peer.text,"source\n");
    }
}
#[derive(Clone)]
pub(super) struct Hit {x:usize,y:usize,group:String,index:usize,versions:[(u64,u64);2],geometry:HitGeometry}

impl NativePanel {
    pub(super) fn apply_hunk(&mut self,group:&str,index:usize,versions:[(u64,u64);2])->bool{
        self.apply_hunk_variant(group,index,versions,false)
    }

    /// Append retains the local block and inserts source lines after it, as an explicit action.
    pub(super) fn apply_nearest_hunk(&mut self,append:bool)->bool{
        let Some((name,group))=self.hunks.iter().find(|(_,group)|group.columns.contains(&self.focus))else{return false};
        let Some(editor)=self.panes.get(&self.focus).and_then(|state|state.editor.as_ref())else{return false};
        let row=editor.vim().doc.location(editor.vim().doc.cursor).0;
        let local=group.columns[0]==self.focus;
        let Some(index)=group.changes.iter().position(|change|{
            let (start,end)=if local {(change.new_start,change.new_end)}else{(change.old_start,change.old_end)};
            row>=start && row<end.max(start+1)
        })else{return false};
        let (name,versions)=(name.clone(),group.versions);
        self.apply_hunk_variant(&name,index,versions,append)
    }

    fn apply_hunk_variant(&mut self,group:&str,index:usize,versions:[(u64,u64);2],append:bool)->bool{
        let Some(group)=self.hunks.get(group).cloned()else{return false};
        if self.locked_panes.contains(&group.columns[0]) {return false;}
        for id in &group.columns {
            if let Some(editor)=self.panes.get_mut(id).and_then(|state|state.editor.as_mut()){editor.refresh_shared_documents();}
        }
        let current=group.columns.iter().map(|id|self.panes.get(id).and_then(|state|state.editor.as_ref()).map(|editor|(editor.vim().doc.opening,editor.vim().doc.revision))).collect::<Option<Vec<_>>>();
        if current.as_deref()!=Some(&versions[..]) || versions!=group.versions {
            self.error=Some("差异块已变化，请等待重新计算后再应用。".into());return false;
        }
        if !self.panes.get(&group.columns[0]).is_some_and(|state|state.bound_handle.is_some())
            || !self.frame.panes.iter().any(|pane|pane.id==group.columns[0] && matches!(&pane.content,Content::Text{document} if !document.read_only && document.binding.is_some())) {return false;}
        let Some(change)=group.changes.get(index)else{return false};
        let source=&self.panes[&group.columns[1]].editor.as_ref().unwrap().vim().doc;
        let boundary=|doc:&Document,line:usize|doc.starts.get(line).copied().unwrap_or(doc.text.len());
        if append && change.old_start==change.old_end {return false;}
        let mut replacement=source.text[boundary(source,change.old_start)..boundary(source,change.old_end)].to_string();
        let target=self.panes.get_mut(&group.columns[0]).unwrap().editor.as_mut().unwrap();
        let doc=&target.vim().doc;let end=boundary(doc,change.new_end);
        let start=if append {end}else{boundary(doc,change.new_start)};
        if append && start>0 && !doc.text[..start].ends_with('\n') && !replacement.is_empty(){replacement.insert(0,'\n');}
        let range=start..end;
        target.edit(|vim,_|{vim.doc.replace(range,&replacement,true);nanobug::vim::Action::None});
        self.focus=group.columns[0].clone();self.local_focus=Some(self.focus.clone());
        self.refresh_edited_projection();true
    }

    /// Hit testing uses the versions and geometry that produced the displayed arrow.
    pub(super) fn hunk_press(&mut self,x:usize,y:usize)->bool{
        let Some(hit)=self.hunk_hits.iter().find(|hit|hit.x==x&&hit.y==y).cloned()else{return false};
        if hit.geometry!=self.hit_geometry(){return true;}
        self.apply_hunk(&hit.group,hit.index,hit.versions);true
    }

    pub(super) fn hunk_layers(&mut self,metrics:Metrics,spacing:&TextSpacing,cx:&mut App)->Vec<GridLayer>{
        self.hunk_hits.clear();if self.menu_open(){return vec![];}
        let viewport=self.context_viewport();if viewport.w==0||viewport.h==0{return vec![];}
        let geometry=self.hit_geometry();let mut frame=Frame::new(viewport.w,viewport.h);
        for (name,group) in &self.hunks {
            let (Some(left),Some(right))=(self.pane_area(&group.columns[0]),self.content_area(&group.columns[1]))else{continue};
            let Some(editor)=self.panes.get(&group.columns[1]).and_then(|state|state.editor.as_ref())else{continue};
            if group.columns.iter().enumerate().any(|(index,id)|self.panes.get(id).and_then(|state|state.editor.as_ref()).is_none_or(|editor|(editor.vim().doc.opening,editor.vim().doc.revision)!=group.versions[index])){continue;}
            let top=editor.buffer().scroll.y().position();
            let first=group.changes.partition_point(|change|editor.comparison_line_row(change.old_start.min(editor.vim().doc.starts.len().saturating_sub(1))) as f32+1.<top);
            for (index,change) in group.changes.iter().enumerate().skip(first){
                let row=editor.comparison_line_row(change.old_start.min(editor.vim().doc.starts.len().saturating_sub(1)));
                let screen=row as f32-editor.buffer().scroll.y().position();
                if screen<0.{continue;}if screen>=right.h as f32{break;}
                let (x,y)=(left.x+left.w,right.y+screen.floor() as usize);
                if !viewport.contains(x,y){continue;}
                frame.styled_label(y-viewport.y,x-viewport.x..x-viewport.x+1,"←",GOLD,spacing,LabelStyle::Text);
                self.hunk_hits.push(Hit{x,y,group:name.clone(),index,versions:group.versions,geometry:geometry.clone()});
            }
        }
        let layer=self.hunk_layer.get_or_insert_with(||cx.new(|_|RenderPanel::new(metrics)));
        layer.update(cx,|panel,cx|panel.set(frame,cx));
        vec![GridLayer{panel:layer.clone(),bounds:viewport.pixels(metrics),clip:Some(viewport.pixels(metrics))}]
    }
}
