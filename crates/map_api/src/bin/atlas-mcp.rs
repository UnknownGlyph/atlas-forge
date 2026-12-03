//! atlas-mcp: an MCP server (stdio) offering queries of one Atlas Forge
//! world as tools, and edits that change a draft only (never the file
//! opened); `draft_save` writes the draft to another file, to be looked at
//! and taken in the application.
//!
//!   atlas-mcp <world.atlas | --demo | --test-world | --blank> [--out-dir <folder>]
//!
//! JSON-RPC messages, one per line, on stdin and stdout; diagnostics go to
//! stderr. Nothing here changes the file opened or reaches the network.
//! Files are written only inside the output folder (by default the folder
//! of the world opened, or the current one), never over the world opened
//! and never over a file the server did not write itself (see
//! `map_api::guard`): the requests come from a model, and a model may be
//! led by the text it reads.

use std::io::{BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(src) = args.first().cloned() else {
        eprintln!("用法：atlas-mcp <工程.atlas | --demo | --test-world | --blank> [--out-dir 文件夹]");
        std::process::exit(2);
    };
    let out_dir = match args.iter().position(|a| a == "--out-dir") {
        Some(i) => std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| {
            eprintln!("--out-dir 后面需要一个文件夹");
            std::process::exit(2);
        })),
        None => std::path::Path::new(&src).parent().filter(|p| !src.starts_with("--") && !p.as_os_str().is_empty()).map_or_else(|| std::path::PathBuf::from("."), |p| p.to_path_buf()),
    };
    if !out_dir.is_dir() {
        eprintln!("输出文件夹不存在：{}", out_dir.display());
        std::process::exit(2);
    }
    let mut session = match map_api::Session::from_arg(&src) {
        Ok(s) => s.with_outputs(map_api::guard::Outputs::Within(out_dir.clone())),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    eprintln!("atlas-mcp：{}（版本 {}）；输出文件夹 {}", session.doc().meta.name, session.version(), out_dir.display());
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = map_api::mcp::handle_line(&mut session, &line) {
            if writeln!(out, "{answer}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}
