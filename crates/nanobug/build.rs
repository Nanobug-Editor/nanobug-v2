use std::path::Path;

fn main() {
    // Assets, plugin sources and test fixtures belong to the workspace, not the editor package.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("editor package lives in crates/nanobug");
    println!(
        "cargo:rustc-env=NANOBUG_WORKSPACE_DIR={}",
        workspace.display()
    );

    let assets = workspace.join("assets");
    let resource = assets.join("nanobug.rc");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", resource.display());
    println!(
        "cargo:rerun-if-changed={}",
        assets.join("nanobug.ico").display()
    );

    embed_resource::compile_for(
        resource,
        ["nanobug"],
        embed_resource::ParamsIncludeDirs([assets]),
    )
    .manifest_required()
    .expect("compile the Nanobug Windows application icon");
}
