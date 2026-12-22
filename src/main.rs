mod app;
mod index;

use index::{SearchOptions, build_index, format_bytes, search_index};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn default_root() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn print_help() {
    println!(
        "EveryTux {} — Native Linux port of Everything (Rust)\n\n\
         USAGE:\n\
         \teverytux                                         Launch the graphical interface\n\
         \teverytux --search <QUERY> [--root <DIR>] [--limit <N>]  Instant CLI search\n\
         \teverytux --stats [--root <DIR>]                  Show index statistics\n\
         \teverytux --help                                  Show this help message\n\n\
         QUERY SYNTAX:\n\
         \text:rs main        Filter by .rs extension + term 'main'\n\
         \t*.iso              Wildcard matching (* and ?)\n\
         \tdir: / file:       Folders only or files only",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.is_empty() {
        let root = default_root();
        let options = eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([920.0, 620.0])
                .with_min_inner_size([640.0, 420.0])
                .with_title("EveryTux — Instant File Search for Linux"),
            ..Default::default()
        };
        return match eframe::run_native(
            "EveryTux",
            options,
            Box::new(move |cc| Ok(Box::new(app::EveryTuxApp::new(cc, root)))),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("GUI error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    match args[0].as_str() {
        "-h" | "--help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "--stats" => {
            let mut root = default_root();
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--root" {
                    if let Some(r) = args.get(i + 1) {
                        root = PathBuf::from(r);
                        i += 1;
                    }
                }
                i += 1;
            }
            let t0 = Instant::now();
            let entries = build_index(&root, None, None);
            let elapsed = t0.elapsed();
            let dirs = entries.iter().filter(|e| e.is_dir).count();
            let files = entries.len() - dirs;
            let total_bytes: u64 = entries.iter().map(|e| e.size).sum();
            println!("Root folder: {}", root.display());
            println!("Entries:     {} ({} files, {} folders)", entries.len(), files, dirs);
            println!("Total size:  {}", format_bytes(total_bytes));
            println!("Index time:  {:.2} s", elapsed.as_secs_f64());
            ExitCode::SUCCESS
        }
        "--search" => {
            let Some(query) = args.get(1) else {
                eprintln!("Please specify a search query: everytux --search <QUERY>");
                return ExitCode::FAILURE;
            };
            let mut root = default_root();
            let mut limit = 50usize;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" => {
                        if let Some(r) = args.get(i + 1) {
                            root = PathBuf::from(r);
                            i += 1;
                        }
                    }
                    "--limit" => {
                        if let Some(l) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                            limit = l;
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }

            let t0 = Instant::now();
            let entries = build_index(&root, None, None);
            let index_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let t1 = Instant::now();
            let opts = SearchOptions {
                max_results: limit,
                ..Default::default()
            };
            let hits = search_index(&entries, query, &opts);
            let search_ms = t1.elapsed().as_secs_f64() * 1000.0;

            for idx in &hits {
                let e = &entries[*idx];
                println!("{}", e.full_path().display());
            }
            eprintln!(
                "--- {} matches (search: {:.2} ms, index: {} entries in {:.0} ms) ---",
                hits.len(),
                search_ms,
                entries.len(),
                index_ms
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("Unknown argument: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}
