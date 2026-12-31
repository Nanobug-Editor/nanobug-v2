//! Minimal subprocess used by the language-server lifecycle tests.

use std::{
    fs::{self, OpenOptions},
    io::{self, BufRead, Read, Write},
};

fn main() -> io::Result<()> {
    // A second fixture role holds a real wire request until its owning worker is torn down.
    if std::env::args().nth(1).as_deref() == Some("language-adapter") {
        let root = std::env::current_exe()?.parent().unwrap().to_owned();
        let lease = fs::File::create(root.join("adapter.lock"))?;
        lease.try_lock().map_err(io::Error::from)?;
        io::stdout().write_all(&fs::read(root.join("hello"))?)?;
        io::stdout().flush()?;
        let mut input = io::stdin().lock();
        if input.read_line(&mut String::new())? > 0 {
            fs::write(root.join("adapting"), b"")?;
            input.read_line(&mut String::new())?;
        }
        return Ok(());
    }
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open("server.lock")?;
    if lease.try_lock().is_err() {
        fs::write(
            "overlapping-server",
            "the old language server is still alive",
        )?;
        return Ok(());
    }
    writeln!(
        OpenOptions::new()
            .append(true)
            .create(true)
            .open("launches.txt")?,
        "{}",
        std::process::id()
    )?;
    let generation = fs::read_to_string("launches.txt")?.lines().count();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut length = None;
        loop {
            let mut header = String::new();
            if input.read_line(&mut header)? == 0 {
                return Ok(());
            }
            let header = header.trim();
            if header.is_empty() {
                break;
            }
            if let Some(number) = header.strip_prefix("Content-Length:") {
                length = number.trim().parse::<usize>().ok();
            }
        }
        let Some(length) = length else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let mut body = vec![0; length];
        input.read_exact(&mut body)?;
        let body = String::from_utf8_lossy(&body);
        if body.contains(r#""method":"initialize""#) {
            fs::write(format!("initialize-{generation}.json"), body.as_bytes())?;
            let reply = r#"{"jsonrpc":"2.0","id":0,"result":{"capabilities":{"textDocumentSync":1,"completionProvider":{}}}}"#;
            write!(output, "Content-Length: {}\r\n\r\n{reply}", reply.len())?;
            output.flush()?;
        } else if body.contains(r#""method":"textDocument/didOpen""#) {
            fs::write("opening.tmp", body.as_bytes())?;
            fs::rename("opening.tmp", format!("open-{generation}.json"))?;
        }
    }
}
