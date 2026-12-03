/// Embed the application icon in the Windows editor binary; other targets are unchanged.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/nanobug.rc");
    println!("cargo:rerun-if-changed=assets/nanobug.ico");

    embed_resource::compile_for(
        "assets/nanobug.rc",
        ["nanobug"],
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .expect("compile the Nanobug Windows application icon");
}
