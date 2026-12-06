//! Native document-save coordination precedes explicit repository tools, on the same owner.
use super::*;
use anyhow::{ensure,Result};
use serde_json::Value;
use crate::plugins::session::RepositoryTool;

impl Engine {
    /// Check permissions before any editor save; retain a bounded immutable command until ack.
    pub(super) fn prepare_repository_tool(&mut self,key:Key,generation:u64,token:u32,user_event:bool,
        root:String,tool:String,args:Vec<String>,mut stdin:String,operation_id_field:String) {
        let checked=(||->Result<PathBuf>{
            let _=self.tool_source(&key,&tool,user_event)?;
            ensure!(self.records.get(&key.namespace).is_some_and(|record|record.grants.contains(&Permission::ChangeFiles)),
                "Saving repository documents requires ChangeFiles permission");
            ensure!(stdin.len()<=256*1024 && root.len()<=32768,"Repository request exceeds bounds");
            ensure!(operation_id_field.len()<=256,"Invalid operation ID pointer");
            let mut payload:Value=serde_json::from_str(&stdin)?;
            let field=payload.pointer_mut(&operation_id_field).filter(|field|field.is_string()).context("Operation ID must name an existing string field")?;
            let nanos=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
            *field=Value::String(format!("{nanos:x}-{:x}-{:x}",std::process::id(),self.next()));
            stdin=serde_json::to_string(&payload)?;
            ensure!(stdin.len()<=256*1024,"Prepared repository request exceeds bounds");
            tools::check_args(&args)?;
            let root=std::fs::canonicalize(root)?;
            let project=std::fs::canonicalize(&self.projects.get(&key.instance.project).context("Project was closed")?.root)?;
            ensure!(project.starts_with(&root),"Repository does not contain the owning project");
            ensure!(root.join(".git").exists(),"Repository root has no Git metadata");
            ensure!(self.view.repository_tools.len()<16 && !self.view.repository_tools.values().any(|request|request.project==key.instance.project),
                "A repository operation is already preparing");
            Ok(root)
        })();
        match checked {
            Ok(root)=>{
                let id=self.next();
                *self.tool_writes.entry(key.clone()).or_default()+=1;
                self.view.repository_tools.insert(id,RepositoryTool{project:key.instance.project,root,owner:key,
                    generation,token,tool,args,stdin});
                self.changed=true;
            },
            Err(error)=>self.tool_reply(key,generation,token,Err(format!("{error:#}"))),
        }
    }

    /// Removing the request consumes the ack; stale instances and duplicate acks cannot execute.
    pub(super) fn repository_saved(&mut self,id:u64,result:std::result::Result<(),String>) {
        let Some(request)=self.view.repository_tools.remove(&id) else{return};
        self.finish_tool_write(&request.owner);
        self.changed=true;
        if !self.lifecycle.wanted.contains_key(&request.owner) || !self.lifecycle.runtimes.get(&request.owner.namespace)
            .is_some_and(|runtime|runtime.generation==request.generation && runtime.worker.is_some()) {return;}
        match result {
            Ok(())=>self.run_tool(request.owner,request.generation,request.token,true,request.tool,request.args,Some(request.stdin)),
            Err(error)=>self.tool_reply(request.owner,request.generation,request.token,Err(format!("保存未完成，Git 操作未执行：{error}"))),
        }
    }
}
