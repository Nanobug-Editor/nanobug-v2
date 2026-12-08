//! Build deterministic, synthetic Git stress data in the user's dedicated test repository.
//! Compile with rustc directly; this utility does not require the editor or its UI dependencies.

use std::{
    error::Error,
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Dedicated namespace makes reruns fail safely instead of replacing an existing fixture.
const BRANCH: &str = "refs/heads/codex/stress/20261207";
/// Mainline length exercises multiple deep history pages in the real editor.
const COMMITS: usize = 20_000;
/// Directory depth and file count exercise tree publication and subtree selection.
const FILES: usize = 10_000;

/// Construct a quiet Git process rooted at `root`, without a separate console on Windows.
fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Run `args` in `root`, returning UTF-8 output or the exact failed command's diagnostic.
fn git(root: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = command(root).args(args).output()?;
    if !output.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// Emit Git's byte-counted payload; `bytes` can include UTF-8, newlines or binary zeroes.
fn data(out: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    writeln!(out, "data {}", bytes.len())?;
    out.write_all(bytes)?;
    writeln!(out)
}

/// Start one marked commit on `reference`, preserving explicit first and optional merge parents.
fn commit(
    out: &mut impl Write,
    reference: &str,
    mark: usize,
    parent: &str,
    merge: Option<usize>,
    message: &str,
) -> std::io::Result<()> {
    writeln!(out, "commit {reference}\nmark :{mark}")?;
    writeln!(
        out,
        "committer Nanobug Stress <stress@example.invalid> {} +0800",
        1_797_000_000 + mark
    )?;
    data(out, message.as_bytes())?;
    writeln!(out, "from {parent}")?;
    if let Some(merge) = merge {
        writeln!(out, "merge :{merge}")?;
    }
    Ok(())
}

/// Write an inline synthetic file at an ASCII repository-relative `path` in the current commit.
fn file(out: &mut impl Write, path: &str, bytes: &[u8]) -> std::io::Result<()> {
    writeln!(out, "M 100644 inline {path}")?;
    data(out, bytes)
}

/// Stable nested paths ensure directory selection includes several levels and many siblings.
fn file_path(index: usize) -> String {
    format!(
        "stress/files/group_{:03}/layer_{:02}/module_{index:05}.rs",
        index / 100,
        index % 10
    )
}

/// Generate a large Rust file with sparse, widely separated edits when `changed` is true.
fn large_rust(changed: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(18_000_000);
    for line in 0..200_000 {
        let value = if changed && [30, 100_000, 199_970].contains(&line) {
            "updated"
        } else {
            "original"
        };
        writeln!(
            bytes,
            "pub const ITEM_{line:06}: &str = \"{value}: synthetic payload 中文 line {line:06}\";"
        )
        .unwrap();
    }
    bytes
}

/// Generate a Markdown body and a long-line text body; content is exclusively synthetic.
fn other_large_files() -> (Vec<u8>, Vec<u8>) {
    let mut markdown = Vec::with_capacity(5_000_000);
    for line in 0..60_000 {
        writeln!(
            markdown,
            "- Entry {line:06}: **synthetic** data for scrolling, folding, and 中文 text."
        )
        .unwrap();
    }
    let mut long_lines = Vec::with_capacity(4_200_000);
    for line in 0..128 {
        write!(long_lines, "row-{line:03} ").unwrap();
        long_lines.extend(std::iter::repeat_n(b'x', 32_768));
        long_lines.push(b'\n');
    }
    (markdown, long_lines)
}

/// Refuse non-test repositories, dirty checkouts and an existing stress namespace before writing.
fn verify_target(root: &Path) -> Result<String, Box<dyn Error>> {
    let remote = git(root, &["remote", "get-url", "origin"])?;
    if remote != "https://github.com/T-miracle/nanobug-git-test.git"
        && remote != "git@github.com:T-miracle/nanobug-git-test.git"
    {
        return Err("Only the dedicated T-miracle/nanobug-git-test repository is allowed".into());
    }
    if !git(root, &["status", "--porcelain=v1"])?.is_empty() {
        return Err("Preserving existing changes: the test checkout must be clean".into());
    }
    if !git(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/codex/stress",
            "refs/tags/stress-20261207",
        ],
    )?
    .is_empty()
    {
        return Err(
            "Stress refs already exist; inspect and reuse them instead of overwriting".into(),
        );
    }
    git(root, &["rev-parse", "HEAD"])
}

/// Import history into a new branch, then leave staged and unstaged files for checkbox tests.
fn generate(root: &Path) -> Result<(), Box<dyn Error>> {
    let base = verify_target(root)?;
    let mut process = command(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut out = BufWriter::new(process.stdin.take().ok_or("fast-import input")?);
    let mut mark = 1;
    commit(
        &mut out,
        BRANCH,
        mark,
        &base,
        None,
        "test: seed ten thousand files and large comparison fixtures",
    )?;
    for index in 0..FILES {
        file(
            &mut out,
            &file_path(index),
            format!("// Synthetic fixture {index}\npub const VALUE: usize = {index};\n").as_bytes(),
        )?;
    }
    let before = large_rust(false);
    let (markdown, long_lines) = other_large_files();
    file(&mut out, "stress/large/lines_200k.rs", &before)?;
    file(&mut out, "stress/large/lines_60k.md", &markdown)?;
    file(&mut out, "stress/large/long_lines.txt", &long_lines)?;
    let binary: Vec<u8> = (0..8 * 1024 * 1024)
        .map(|index| (index % 251) as u8)
        .collect();
    file(&mut out, "stress/large/binary_8m.bin", &binary)?;
    writeln!(out)?;
    let mut main_mark = mark;
    let mut topics = 0;
    for index in 1..=COMMITS {
        let mut merge = None;
        if index % 80 == 0 {
            topics += 1;
            let reference = format!("refs/heads/codex/stress/topics/topic_{topics:03}");
            let mut parent = main_mark;
            for part in 0..2 {
                mark += 1;
                commit(
                    &mut out,
                    &reference,
                    mark,
                    &format!(":{parent}"),
                    None,
                    &format!("test(topic-{topics:03}): branch step {part}"),
                )?;
                file(
                    &mut out,
                    &format!("stress/topics/topic_{topics:03}.txt"),
                    format!("synthetic topic {topics}; step {part}\n").as_bytes(),
                )?;
                writeln!(out)?;
                parent = mark;
            }
            merge = Some(parent);
        }
        mark += 1;
        commit(
            &mut out,
            BRANCH,
            mark,
            &format!(":{main_mark}"),
            merge,
            &format!(
                "test(stress): history {index:05} / {COMMITS}, unicode 中文 and a deliberately long description for ellipsis"
            ),
        )?;
        file(
            &mut out,
            "stress/progress.txt",
            format!("Synthetic history position: {index}\n").as_bytes(),
        )?;
        if merge.is_some() {
            file(
                &mut out,
                &format!("stress/topics/topic_{topics:03}.txt"),
                format!("synthetic topic {topics}; step 1\n").as_bytes(),
            )?;
        }
        writeln!(out)?;
        main_mark = mark;
        if index % 80 == 0 {
            writeln!(
                out,
                "tag stress-20261207/point_{index:05}\nfrom :{mark}\ntagger Nanobug Stress <stress@example.invalid> {} +0800",
                1_797_000_000 + mark
            )?;
            data(
                &mut out,
                format!("Synthetic stress tag at {index}").as_bytes(),
            )?;
        }
        if index % 2_000 == 0 {
            eprintln!("Imported mainline {index}/{COMMITS}");
        }
    }
    mark += 1;
    commit(
        &mut out,
        BRANCH,
        mark,
        &format!(":{main_mark}"),
        None,
        "test: sparse edits in large files for diff and folding",
    )?;
    let after = large_rust(true);
    file(&mut out, "stress/large/lines_200k.rs", &after)?;
    let mut changed_markdown = markdown.clone();
    changed_markdown.extend_from_slice(b"\n## New synthetic section\n");
    file(&mut out, "stress/large/lines_60k.md", &changed_markdown)?;
    let mut changed_long_lines = long_lines.clone();
    changed_long_lines[50_000..50_008].copy_from_slice(b"CHANGED!");
    file(&mut out, "stress/large/long_lines.txt", &changed_long_lines)?;
    writeln!(out, "\ndone")?;
    out.flush()?;
    drop(out);
    if !process.wait()?.success() {
        return Err("fast-import failed; generated refs were preserved for diagnosis".into());
    }
    git(root, &["switch", "codex/stress/20261207"])?;
    let mut staged = Vec::new();
    for index in 0..600 {
        let path = file_path(index);
        fs::write(
            root.join(&path),
            format!(
                "// Modified synthetic fixture {index}\npub const VALUE: usize = {};\n",
                index + 1
            ),
        )?;
        if index < 150 {
            staged.push(path);
        }
    }
    let mut stage = vec!["add", "--"];
    stage.extend(staged.iter().map(String::as_str));
    git(root, &stage)?;
    println!(
        "branch=codex/stress/20261207\nnew_commits={mark}\ntopic_branches={topics}\ntags={topics}\nfiles={FILES}\nlarge_rust_bytes={}\nmarkdown_bytes={}\nlong_lines_bytes={}\nbinary_bytes={}\nstaged=150\nunstaged=450",
        after.len(),
        changed_markdown.len(),
        changed_long_lines.len(),
        binary.len()
    );
    Ok(())
}

/// Add size/line-boundary comparisons on a separate ref without touching the index or worktree.
fn boundaries(root: &Path) -> Result<(), Box<dyn Error>> {
    let reference = "refs/heads/codex/stress/text-boundaries";
    let remote = git(root, &["remote", "get-url", "origin"])?;
    if remote != "https://github.com/T-miracle/nanobug-git-test.git"
        && remote != "git@github.com:T-miracle/nanobug-git-test.git"
    {
        return Err("Only the dedicated T-miracle/nanobug-git-test repository is allowed".into());
    }
    if !git(root, &["for-each-ref", "--format=%(refname)", reference])?.is_empty() {
        return Err("Boundary fixtures already exist; reuse them instead of overwriting".into());
    }
    let base = git(root, &["rev-parse", "HEAD"])?;
    let status = git(root, &["status", "--porcelain=v1"])?;
    let mut process = command(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut out = BufWriter::new(process.stdin.take().ok_or("fast-import input")?);
    for changed in [false, true] {
        commit(
            &mut out,
            reference,
            if changed { 2 } else { 1 },
            if changed { ":1" } else { &base },
            None,
            if changed {
                "test: sparse edits near diff limits"
            } else {
                "test: seed diff boundary files"
            },
        )?;
        let mut near_limit = Vec::new();
        for row in 0..49_000 {
            let value = usize::from(changed && [7, 24_500, 48_990].contains(&row));
            writeln!(near_limit, "const V{row:05}={value};")?;
        }
        file(&mut out, "stress/boundary/near_limit.rs", &near_limit)?;
        let mut long = vec![b'x'; 32_767];
        long.push(b'\n');
        let mut long = long.repeat(16);
        if changed {
            long[60_000] = b'y';
        }
        file(&mut out, "stress/boundary/long_lines.txt", &long)?;
        let mut too_many = b"a\n".repeat(50_001);
        if changed {
            too_many[40] = b'b';
        }
        file(&mut out, "stress/boundary/over_line_limit.txt", &too_many)?;
        let mut too_big = vec![b'x'; 1_048_577];
        if changed {
            too_big[40] = b'y';
        }
        file(&mut out, "stress/boundary/over_byte_limit.txt", &too_big)?;
        let mut binary = vec![0_u8; 100_000];
        if changed {
            binary[40] = 1;
        }
        file(&mut out, "stress/boundary/binary.bin", &binary)?;
        writeln!(out)?;
    }
    writeln!(out, "done")?;
    out.flush()?;
    drop(out);
    if !process.wait()?.success() {
        return Err("Boundary fast-import failed".into());
    }
    if git(root, &["status", "--porcelain=v1"])? != status
        || git(root, &["rev-parse", "HEAD"])? != base
    {
        return Err("Fixture unexpectedly changed the active checkout".into());
    }
    println!(
        "branch={reference}\nnear_limit_lines=49000\nnear_limit_bytes=784000\nlong_lines_bytes=524288\nworktree_preserved=true"
    );
    Ok(())
}

/// Accept a dedicated repository path and optional boundary mode; never perform network operations.
fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or("usage: git_stress_fixture <test-repository>")?,
    );
    let mode = args.next();
    if args.next().is_some() {
        return Err("Expected a repository path and optional --boundaries".into());
    }
    let root = root.canonicalize()?;
    match mode.as_deref().and_then(|value| value.to_str()) {
        None => generate(&root),
        Some("--boundaries") => boundaries(&root),
        _ => Err("Expected --boundaries".into()),
    }
}
